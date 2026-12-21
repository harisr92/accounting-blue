//! GST invoice domain types

use super::hsn_lookup::{is_valid_hsn_sac, HsnMaster};
use super::print::{PartyError, PartyRole};
use super::seller::{RawSeller, SellerRegistration};
use crate::document::discount::{Discount, DiscountError};
use crate::document::{
    check_line_fields, Document, DocumentLine, LineError, TaxBreakdown, TaxComponent, TaxRegime,
};
use crate::gst::tax::gst::{GstCalculation, GstError, GstRegime, CGST_CODE, IGST_CODE, SGST_CODE};
use crate::money::{percent_of, round_money};
use bigdecimal::{BigDecimal, Zero};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Characters a GSTIN is built from, in the order the checksum algorithm assigns them values
const GSTIN_CHARSET: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Length of a GSTIN
const GSTIN_LEN: usize = 15;

/// Maximum length of an invoice number (Rule 46 of the CGST Rules)
const INVOICE_NUMBER_MAX_LEN: usize = 16;

/// Largest GST rate a line item may carry, as a percentage
const MAX_GST_RATE: u32 = 100;

/// Invoice value above which an inter-state supply to an unregistered buyer is B2CL, for
/// invoices dated on or after [`b2cl_threshold_revised_from`] (Notification 12/2024-Central Tax)
pub const B2CL_THRESHOLD_RUPEES: u32 = 100_000;

/// The B2CL threshold for invoices dated before [`b2cl_threshold_revised_from`]
pub const B2CL_THRESHOLD_BEFORE_REVISION_RUPEES: u32 = 250_000;

/// Year, month and day from which [`B2CL_THRESHOLD_RUPEES`] applies
const B2CL_THRESHOLD_REVISED_FROM: (i32, u32, u32) = (2024, 8, 1);

/// A validated GST Identification Number
///
/// A GSTIN is 15 characters, laid out as:
///
/// | Position | Meaning                                          |
/// |----------|--------------------------------------------------|
/// | 1-2      | State code (`01`-`38`, `97` or `99`)             |
/// | 3-12     | PAN of the taxpayer (`AAAAA9999A`)               |
/// | 13       | Entity number for the same PAN (`1`-`9`, `A`-`Z`) |
/// | 14       | `Z` by default                                   |
/// | 15       | Mod-36 checksum over the first 14 characters     |
///
/// Lowercase input is accepted and normalised to uppercase. Deserialising goes through the same
/// validation, so a `Gstin` value is always well-formed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Gstin(String);

impl Gstin {
    /// Parse and validate a GSTIN
    ///
    /// # Errors
    ///
    /// [`InvoiceError::InvalidGstin`] naming the first rule the value breaks.
    pub fn parse(value: &str) -> Result<Self, InvoiceError> {
        let gstin = value.to_ascii_uppercase();
        check_gstin(gstin.as_bytes()).map_err(|reason| InvoiceError::InvalidGstin {
            value: value.to_string(),
            reason,
        })?;
        Ok(Self(gstin))
    }

    /// The GSTIN as a string
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Two-digit state code the taxpayer is registered in
    #[must_use]
    pub fn state_code(&self) -> &str {
        &self.0[0..2]
    }

    /// PAN embedded in the GSTIN
    #[must_use]
    pub fn pan(&self) -> &str {
        &self.0[2..12]
    }
}

/// Why a GSTIN was rejected
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GstinError {
    /// Not exactly 15 characters
    #[error("must be exactly {GSTIN_LEN} characters")]
    Length,
    /// The first two characters are not a known state code
    #[error("invalid state code")]
    StateCode,
    /// Characters 3-12 are not shaped like a PAN
    #[error("characters 3-12 must be a PAN (AAAAA9999A)")]
    Pan,
    /// Character 13 is not 1-9 or A-Z
    #[error("entity number must be 1-9 or A-Z")]
    EntityNumber,
    /// Character 14 is not `Z`
    #[error("character 14 must be 'Z'")]
    DefaultZ,
    /// The check character does not match
    #[error("checksum mismatch, expected '{expected}'")]
    Checksum {
        /// The check character the first 14 characters call for
        expected: char,
    },
}

/// Run every GSTIN rule over an uppercased value
fn check_gstin(bytes: &[u8]) -> Result<(), GstinError> {
    let (Some(body), Some(&check), GSTIN_LEN) = (bytes.get(..14), bytes.get(14), bytes.len())
    else {
        return Err(GstinError::Length);
    };

    check_rule(is_valid_state_code(&body[0..2]), GstinError::StateCode)?;
    check_rule(is_pan(&body[2..12]), GstinError::Pan)?;
    check_rule(
        matches!(body[12], b'1'..=b'9') || body[12].is_ascii_uppercase(),
        GstinError::EntityNumber,
    )?;
    check_rule(body[13] == b'Z', GstinError::DefaultZ)?;
    match gstin_checksum(body) {
        Some(expected) if expected == check => Ok(()),
        Some(expected) => Err(GstinError::Checksum {
            expected: char::from(expected),
        }),
        // Unreachable after the checks above, which admit only charset characters
        None => Err(GstinError::Pan),
    }
}

fn check_rule(holds: bool, error: GstinError) -> Result<(), GstinError> {
    if holds {
        Ok(())
    } else {
        Err(error)
    }
}

/// Code of the centre jurisdiction, which a GSTIN may start with but which is never a place of
/// supply
const CENTRE_JURISDICTION_CODE: u32 = 99;

/// State and union territory codes, plus `97` (other territory) and `99` (centre jurisdiction)
fn is_valid_state_code(code: &[u8]) -> bool {
    state_code_number(code).is_some_and(|n| is_place_of_supply(n) || n == CENTRE_JURISDICTION_CODE)
}

/// State and union territory codes, plus `97` (other territory): the codes goods or services can
/// be supplied to
fn is_place_of_supply(code: u32) -> bool {
    matches!(code, 1..=38 | 97)
}

/// A state code's digits as a number, if they are all digits
fn state_code_number(code: &[u8]) -> Option<u32> {
    code.iter().try_fold(0u32, |n, d| {
        d.is_ascii_digit().then(|| n * 10 + u32::from(d - b'0'))
    })
}

/// Whether ten characters have the shape of a PAN: five letters, four digits, one letter
fn is_pan(pan: &[u8]) -> bool {
    pan.len() == 10
        && pan[0..5].iter().all(u8::is_ascii_uppercase)
        && pan[5..9].iter().all(u8::is_ascii_digit)
        && pan[9].is_ascii_uppercase()
}

/// Compute the GSTIN check character for the first 14 characters
///
/// Returns `None` if any character is outside [`GSTIN_CHARSET`].
pub(super) fn gstin_checksum(body: &[u8]) -> Option<u8> {
    let radix = GSTIN_CHARSET.len();
    let sum = body
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let value = GSTIN_CHARSET.iter().position(|x| x == c)?;
            let product = value * if i % 2 == 0 { 1 } else { 2 };
            Some(product / radix + product % radix)
        })
        .sum::<Option<usize>>()?;

    GSTIN_CHARSET.get((radix - sum % radix) % radix).copied()
}

impl FromStr for Gstin {
    type Err = InvoiceError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<String> for Gstin {
    type Error = InvoiceError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<Gstin> for String {
    fn from(gstin: Gstin) -> Self {
        gstin.0
    }
}

impl fmt::Display for Gstin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A validated two-digit GST state code naming a place of supply, such as `27` for Maharashtra
///
/// Accepts the state and union territory codes `01`-`38`, plus `97` (other territory). Unlike a
/// [`Gstin`], it refuses `99` (centre jurisdiction), which is a registration and never a place of
/// supply. Deserialising goes through [`StateCode::parse`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct StateCode(String);

impl StateCode {
    /// Parse and validate a state code
    ///
    /// # Errors
    ///
    /// [`InvoiceError::InvalidStateCode`] unless the value is two digits naming a state, a union
    /// territory or `97` (other territory).
    pub fn parse(value: &str) -> Result<Self, InvoiceError> {
        if value.len() == 2 && state_code_number(value.as_bytes()).is_some_and(is_place_of_supply) {
            Ok(Self(value.to_string()))
        } else {
            Err(InvoiceError::InvalidStateCode(value.to_string()))
        }
    }

    /// The code as a string
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for StateCode {
    type Err = InvoiceError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<String> for StateCode {
    type Error = InvoiceError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<StateCode> for String {
    fn from(code: StateCode) -> Self {
        code.0
    }
}

impl fmt::Display for StateCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Who an invoice is issued to
///
/// A registered buyer is identified by its GSTIN, whose state is the place of supply. An
/// unregistered buyer (a B2C supply) has no GSTIN, so the invoice names the place of supply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recipient {
    /// A buyer registered under GST
    Registered(Gstin),
    /// A buyer without a GSTIN
    Unregistered {
        /// State the goods or services are supplied to
        place_of_supply: StateCode,
    },
}

impl Recipient {
    /// An unregistered buyer receiving the supply in `place_of_supply`
    #[must_use]
    pub fn unregistered(place_of_supply: StateCode) -> Self {
        Self::Unregistered { place_of_supply }
    }

    /// State code of the place of supply
    #[must_use]
    pub fn place_of_supply(&self) -> &str {
        match self {
            Self::Registered(gstin) => gstin.state_code(),
            Self::Unregistered { place_of_supply } => place_of_supply.as_str(),
        }
    }

    /// The buyer's GSTIN, if it is registered
    #[must_use]
    pub fn gstin(&self) -> Option<&Gstin> {
        match self {
            Self::Registered(gstin) => Some(gstin),
            Self::Unregistered { .. } => None,
        }
    }

    /// Whether the buyer is registered under GST
    #[must_use]
    pub fn is_registered(&self) -> bool {
        matches!(self, Self::Registered(_))
    }
}

impl fmt::Display for Recipient {
    /// The GSTIN, or `Unregistered (place of supply NN)`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Registered(gstin) => gstin.fmt(f),
            Self::Unregistered { place_of_supply } => {
                write!(f, "Unregistered (place of supply {place_of_supply})")
            }
        }
    }
}

impl From<Gstin> for Recipient {
    fn from(gstin: Gstin) -> Self {
        Self::Registered(gstin)
    }
}

/// How a supply is reported in GSTR-1
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SupplyKind {
    /// To a registered buyer (Table 4)
    B2b,
    /// Inter-state to an unregistered buyer, above the B2CL threshold (Table 5)
    B2cl,
    /// Any other supply to an unregistered buyer (Table 7)
    B2cs,
}

impl fmt::Display for SupplyKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::B2b => "B2B",
            Self::B2cl => "B2CL",
            Self::B2cs => "B2CS",
        })
    }
}

/// The B2CL threshold, in rupees, for an invoice dated `date`
#[must_use]
pub fn b2cl_threshold(date: NaiveDate) -> BigDecimal {
    if date >= b2cl_threshold_revised_from() {
        BigDecimal::from(B2CL_THRESHOLD_RUPEES)
    } else {
        BigDecimal::from(B2CL_THRESHOLD_BEFORE_REVISION_RUPEES)
    }
}

/// First invoice date the lower [`B2CL_THRESHOLD_RUPEES`] applies to
#[must_use]
pub fn b2cl_threshold_revised_from() -> NaiveDate {
    let (year, month, day) = B2CL_THRESHOLD_REVISED_FROM;
    NaiveDate::from_ymd_opt(year, month, day).unwrap_or(NaiveDate::MIN)
}

/// Tax components for an amount, or the sum of them across an invoice
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GstBreakdown {
    /// Taxable value (before GST)
    pub taxable_value: BigDecimal,
    /// Central GST amount
    pub cgst: BigDecimal,
    /// State GST amount
    pub sgst: BigDecimal,
    /// Integrated GST amount
    pub igst: BigDecimal,
    /// Total tax (CGST + SGST + IGST)
    pub total_tax: BigDecimal,
    /// Taxable value plus total tax
    pub total: BigDecimal,
}

impl From<GstCalculation> for GstBreakdown {
    fn from(calculation: GstCalculation) -> Self {
        Self {
            taxable_value: calculation.base_amount,
            cgst: calculation.cgst_amount,
            sgst: calculation.sgst_amount,
            igst: calculation.igst_amount,
            total_tax: calculation.total_gst_amount,
            total: calculation.total_amount,
        }
    }
}

impl From<&TaxBreakdown> for GstBreakdown {
    /// The GST view of a breakdown: its `CGST`, `SGST` and `IGST` components; any other
    /// component counts toward the total tax only
    fn from(breakdown: &TaxBreakdown) -> Self {
        Self {
            taxable_value: breakdown.taxable_value.clone(),
            cgst: breakdown.tax(CGST_CODE),
            sgst: breakdown.tax(SGST_CODE),
            igst: breakdown.tax(IGST_CODE),
            total_tax: breakdown.total_tax.clone(),
            total: breakdown.total.clone(),
        }
    }
}

impl From<&GstBreakdown> for TaxBreakdown {
    /// The breakdown with its CGST, SGST and IGST as components, in that order
    fn from(breakdown: &GstBreakdown) -> Self {
        TaxBreakdown::new(
            breakdown.taxable_value.clone(),
            vec![
                TaxComponent::new(CGST_CODE, breakdown.cgst.clone()),
                TaxComponent::new(SGST_CODE, breakdown.sgst.clone()),
                TaxComponent::new(IGST_CODE, breakdown.igst.clone()),
            ],
        )
    }
}

impl GstBreakdown {
    /// Every amount with its sign flipped, for a document that reduces the supply
    #[must_use]
    pub fn negated(&self) -> Self {
        Self {
            taxable_value: -&self.taxable_value,
            cgst: -&self.cgst,
            sgst: -&self.sgst,
            igst: -&self.igst,
            total_tax: -&self.total_tax,
            total: -&self.total,
        }
    }
}

impl<'a> std::iter::Sum<&'a GstBreakdown> for GstBreakdown {
    fn sum<I: Iterator<Item = &'a GstBreakdown>>(iter: I) -> Self {
        iter.fold(Self::default(), |mut total, line| {
            total += line;
            total
        })
    }
}

impl std::ops::AddAssign<&GstBreakdown> for GstBreakdown {
    fn add_assign(&mut self, other: &GstBreakdown) {
        self.taxable_value += &other.taxable_value;
        self.cgst += &other.cgst;
        self.sgst += &other.sgst;
        self.igst += &other.igst;
        self.total_tax += &other.total_tax;
        self.total += &other.total;
    }
}

/// Whether GST applies to a line, which decides where GSTR-1 reports it
///
/// A taxable line at 0% is a nil-rated supply. Exempt and non-GST lines always carry a rate of
/// 0; [`GstLineItem::exempt`] and [`GstLineItem::non_gst`] build them.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SupplyTreatment {
    /// GST applies at the line's rate; at 0% the supply is nil-rated
    #[default]
    Taxable,
    /// Exempt from GST by notification
    Exempt,
    /// Outside GST altogether, such as petrol or alcohol for human consumption
    NonGst,
}

impl SupplyTreatment {
    /// Whether GST applies, even at 0%
    #[must_use]
    pub fn is_taxable(self) -> bool {
        self == Self::Taxable
    }
}

impl fmt::Display for SupplyTreatment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Taxable => "taxable",
            Self::Exempt => "exempt",
            Self::NonGst => "non-GST",
        })
    }
}

/// A line on a GST invoice
///
/// Deserialising goes through the same validation as [`GstLineItem::new`]; a missing
/// `treatment` reads as [`SupplyTreatment::Taxable`], and a missing `discount` as none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawGstLineItem")]
pub struct GstLineItem {
    /// HSN code (goods) or SAC code (services): 4, 6 or 8 digits
    pub hsn_sac: String,
    /// Item description
    pub description: String,
    /// Quantity supplied
    pub quantity: BigDecimal,
    /// Unit price before GST
    pub unit_price: BigDecimal,
    /// Total GST rate as a percentage (e.g. 18 for 18%); 0 for exempt and non-GST lines
    pub gst_rate: BigDecimal,
    /// Whether GST applies to the line
    pub treatment: SupplyTreatment,
    /// Discount off quantity x unit price, before tax
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discount: Option<Discount>,
    /// Unit the quantity is counted in, such as `NOS` or `KGS`; free text here, reported as the
    /// unit quantity code in GSTR-1's HSN summary. `None` when the line has no unit
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// Unvalidated shape of a [`GstLineItem`], used when deserialising
#[derive(Deserialize)]
struct RawGstLineItem {
    hsn_sac: String,
    description: String,
    quantity: BigDecimal,
    unit_price: BigDecimal,
    gst_rate: BigDecimal,
    #[serde(default)]
    treatment: SupplyTreatment,
    #[serde(default)]
    discount: Option<Discount>,
    #[serde(default)]
    unit: Option<String>,
}

impl TryFrom<RawGstLineItem> for GstLineItem {
    type Error = InvoiceError;

    fn try_from(raw: RawGstLineItem) -> Result<Self, Self::Error> {
        let item = Self::build(
            raw.hsn_sac,
            raw.description,
            raw.quantity,
            raw.unit_price,
            raw.gst_rate,
            raw.treatment,
        )?;
        let item = match raw.unit {
            Some(unit) => item.with_unit(unit),
            None => item,
        };
        match raw.discount {
            Some(discount) => item.with_discount(discount),
            None => Ok(item),
        }
    }
}

impl GstLineItem {
    /// Create a validated taxable line item; at a rate of 0 it is a nil-rated supply
    ///
    /// # Errors
    ///
    /// [`InvoiceError::InvalidHsnSac`] for a malformed code, or [`InvoiceError::InvalidLineItem`]
    /// naming the first rule the other fields break.
    pub fn new(
        hsn_sac: impl Into<String>,
        description: impl Into<String>,
        quantity: BigDecimal,
        unit_price: BigDecimal,
        gst_rate: BigDecimal,
    ) -> Result<Self, InvoiceError> {
        let treatment = SupplyTreatment::Taxable;
        Self::build(
            hsn_sac,
            description,
            quantity,
            unit_price,
            gst_rate,
            treatment,
        )
    }

    /// Create a validated line item for a supply exempt from GST, at a rate of 0
    ///
    /// # Errors
    ///
    /// As [`GstLineItem::new`].
    pub fn exempt(
        hsn_sac: impl Into<String>,
        description: impl Into<String>,
        quantity: BigDecimal,
        unit_price: BigDecimal,
    ) -> Result<Self, InvoiceError> {
        let (rate, treatment) = (BigDecimal::zero(), SupplyTreatment::Exempt);
        Self::build(hsn_sac, description, quantity, unit_price, rate, treatment)
    }

    /// Create a validated line item for a supply outside GST, at a rate of 0
    ///
    /// # Errors
    ///
    /// As [`GstLineItem::new`].
    pub fn non_gst(
        hsn_sac: impl Into<String>,
        description: impl Into<String>,
        quantity: BigDecimal,
        unit_price: BigDecimal,
    ) -> Result<Self, InvoiceError> {
        let (rate, treatment) = (BigDecimal::zero(), SupplyTreatment::NonGst);
        Self::build(hsn_sac, description, quantity, unit_price, rate, treatment)
    }

    /// Validate and assemble a line item of any treatment
    fn build(
        hsn_sac: impl Into<String>,
        description: impl Into<String>,
        quantity: BigDecimal,
        unit_price: BigDecimal,
        gst_rate: BigDecimal,
        treatment: SupplyTreatment,
    ) -> Result<Self, InvoiceError> {
        let hsn_sac = hsn_sac.into();
        if !is_valid_hsn_sac(&hsn_sac) {
            return Err(InvoiceError::InvalidHsnSac(hsn_sac));
        }

        let item = Self {
            hsn_sac,
            description: description.into(),
            quantity,
            unit_price,
            gst_rate,
            treatment,
            discount: None,
            unit: None,
        };
        item.check().map_err(InvoiceError::InvalidLineItem)?;
        Ok(item)
    }

    /// The line with `discount` taken off its quantity x unit price, before tax
    ///
    /// # Errors
    ///
    /// [`InvoiceError::InvalidLineItem`] with [`LineItemError::InvalidDiscount`] if the discount
    /// is out of range or more than the line's [`GstLineItem::gross_value`].
    ///
    /// # Example
    ///
    /// ```
    /// use accounting_core::gst::invoice::{Discount, GstLineItem};
    /// use bigdecimal::BigDecimal;
    ///
    /// # fn main() -> Result<(), accounting_core::gst::invoice::InvoiceError> {
    /// let item = GstLineItem::new("998314", "IT consulting", BigDecimal::from(10),
    ///     BigDecimal::from(1500), BigDecimal::from(18))?
    ///     .with_discount(Discount::Percent(BigDecimal::from(10)))?;
    /// assert_eq!(item.discount_amount(), BigDecimal::from(1500));
    /// assert_eq!(item.taxable_value(), BigDecimal::from(13500));
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_discount(self, discount: Discount) -> Result<Self, InvoiceError> {
        let item = Self {
            discount: Some(discount),
            ..self
        };
        item.check().map_err(InvoiceError::InvalidLineItem)?;
        Ok(item)
    }

    /// The line with its quantity counted in `unit`, such as `NOS`; a blank unit leaves it
    /// without one
    ///
    /// # Example
    ///
    /// ```
    /// use accounting_core::gst::invoice::GstLineItem;
    /// use bigdecimal::BigDecimal;
    ///
    /// # fn main() -> Result<(), accounting_core::gst::invoice::InvoiceError> {
    /// let item = GstLineItem::new("3917", "PVC pipe", BigDecimal::from(5), BigDecimal::from(120),
    ///     BigDecimal::from(18))?
    ///     .with_unit("BKT");
    /// assert_eq!(item.unit.as_deref(), Some("BKT"));
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn with_unit(self, unit: impl Into<String>) -> Self {
        let unit = unit.into().trim().to_string();
        Self {
            unit: (!unit.is_empty()).then_some(unit),
            ..self
        }
    }

    /// Whether the line charges GST: taxable at a rate above 0
    #[must_use]
    pub fn charges_gst(&self) -> bool {
        self.treatment.is_taxable() && !self.gst_rate.is_zero()
    }

    /// The field rules other than the HSN/SAC shape, then the discount
    pub(in crate::gst) fn check(&self) -> Result<(), LineItemError> {
        self.check_fields().and_then(|()| {
            self.discount.as_ref().map_or(Ok(()), |discount| {
                discount
                    .check(&self.gross_value())
                    .map_err(LineItemError::InvalidDiscount)
            })
        })
    }

    /// The rules for the description, quantity, price and rate, leaving out the discount
    pub(super) fn check_fields(&self) -> Result<(), LineItemError> {
        check_line_fields(self)?;
        if !self.treatment.is_taxable() && !self.gst_rate.is_zero() {
            Err(LineItemError::RateOnUntaxedSupply {
                treatment: self.treatment,
                rate: self.gst_rate.clone(),
            })
        } else {
            Ok(())
        }
    }

    /// Create a validated line item at the default GST rate for its HSN/SAC code
    ///
    /// The rate comes from [`HsnMaster::global`], falling back from the exact code to its 6- and
    /// 4-digit headings. Use [`GstLineItem::new`] to charge a different rate.
    ///
    /// # Errors
    ///
    /// [`InvoiceError::InvalidHsnSac`] for a malformed code, [`InvoiceError::UnknownHsnSac`] for a
    /// code the master does not know, [`InvoiceError::NoDefaultRate`] for one it knows without a
    /// checked rate, or any error from [`GstLineItem::new`].
    pub fn with_default_rate(
        hsn_sac: impl Into<String>,
        description: impl Into<String>,
        quantity: BigDecimal,
        unit_price: BigDecimal,
    ) -> Result<Self, InvoiceError> {
        let hsn_sac = hsn_sac.into();
        let master = HsnMaster::global();
        let Some(gst_rate) = master.default_rate(&hsn_sac) else {
            return Err(
                match (is_valid_hsn_sac(&hsn_sac), master.lookup(&hsn_sac)) {
                    (false, _) => InvoiceError::InvalidHsnSac(hsn_sac),
                    (true, None) => InvoiceError::UnknownHsnSac(hsn_sac),
                    (true, Some(_)) => InvoiceError::NoDefaultRate(hsn_sac),
                },
            );
        };

        Self::new(hsn_sac, description, quantity, unit_price, gst_rate)
    }

    /// Value of the line before its discount (quantity x unit price), exactly; see
    /// [`DocumentLine::gross_value`]
    #[must_use]
    pub fn gross_value(&self) -> BigDecimal {
        DocumentLine::gross_value(self)
    }

    /// Rupees the line's discount takes off its [`GstLineItem::gross_value`], rounded to paise;
    /// zero when it has none. See [`DocumentLine::discount_amount`]
    #[must_use]
    pub fn discount_amount(&self) -> BigDecimal {
        DocumentLine::discount_amount(self)
    }

    /// Taxable value of the line: quantity x unit price less the line's discount, exactly
    ///
    /// This is not rounded, and is before any share of an invoice discount;
    /// [`GstDocument::line_breakdowns`] takes that share off and rounds to paise, so its
    /// `taxable_value` is the amount that is invoiced and posted. See
    /// [`DocumentLine::taxable_value`]
    #[must_use]
    pub fn taxable_value(&self) -> BigDecimal {
        DocumentLine::taxable_value(self)
    }

    /// Tax breakdown for this line on its own, split as IGST for inter-state supply or CGST + SGST
    /// otherwise
    ///
    /// # Errors
    ///
    /// [`InvoiceError::Gst`] if the rate fails [`GstRate::validate`](crate::gst::tax::GstRate::validate).
    pub fn breakdown(&self, is_inter_state: bool) -> Result<GstBreakdown, InvoiceError> {
        self.breakdown_on(self.taxable_value(), is_inter_state)
    }

    /// Tax breakdown at this line's rate on `taxable_value`, such as what is left of the line
    /// after its share of an invoice discount
    ///
    /// # Errors
    ///
    /// [`InvoiceError::Gst`] if the rate fails [`GstRate::validate`](crate::gst::tax::GstRate::validate).
    pub fn breakdown_on(
        &self,
        taxable_value: BigDecimal,
        is_inter_state: bool,
    ) -> Result<GstBreakdown, InvoiceError> {
        let regime = GstRegime {
            inter_state: is_inter_state,
        };
        Ok(GstBreakdown::from(
            &regime.line_tax(&taxable_value, &self.gst_rate)?,
        ))
    }
}

impl DocumentLine for GstLineItem {
    fn description(&self) -> &str {
        &self.description
    }

    fn quantity(&self) -> &BigDecimal {
        &self.quantity
    }

    fn unit_price(&self) -> &BigDecimal {
        &self.unit_price
    }

    fn discount(&self) -> Option<&Discount> {
        self.discount.as_ref()
    }

    fn tax_rate(&self) -> &BigDecimal {
        &self.gst_rate
    }
}

/// A tax invoice under Indian GST, to a registered or an unregistered buyer, or a bill of supply
/// from a seller who may not charge tax
///
/// Whether the supply is inter-state (IGST) or intra-state (CGST + SGST) is derived from the
/// seller's state and the place of supply of the [`Recipient`]. A seller under composition or not
/// registered ([`SellerRegistration`]) issues a bill of supply (Rule 49 of the CGST Rules), whose
/// lines carry no tax. Deserialising goes through [`GstInvoice::new`], so the same rules apply; a
/// `seller_gstin` saved before [`SellerRegistration`] existed reads as a regular taxpayer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawGstInvoice")]
pub struct GstInvoice {
    /// Invoice number: at most 16 characters of letters, digits, `-` and `/`
    pub invoice_number: String,
    /// Date of issue
    pub invoice_date: NaiveDate,
    /// Supplier and its registration, which decides whether the document charges tax
    pub seller: SellerRegistration,
    /// Recipient: a registered buyer's GSTIN, or an unregistered buyer's place of supply
    pub buyer: Recipient,
    /// Invoice lines
    pub line_items: Vec<GstLineItem>,
    /// Discount off the subtotal, before tax, shared across the lines by value
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discount: Option<Discount>,
}

/// Unvalidated shape of a [`GstInvoice`], used when deserialising
#[derive(Deserialize)]
struct RawGstInvoice {
    invoice_number: String,
    invoice_date: NaiveDate,
    #[serde(alias = "seller_gstin")]
    seller: RawSeller,
    buyer: Recipient,
    line_items: Vec<GstLineItem>,
    #[serde(default)]
    discount: Option<Discount>,
}

impl TryFrom<RawGstInvoice> for GstInvoice {
    type Error = InvoiceError;

    fn try_from(raw: RawGstInvoice) -> Result<Self, Self::Error> {
        let invoice = Self::new(
            raw.invoice_number,
            raw.invoice_date,
            SellerRegistration::from(raw.seller),
            raw.buyer,
            raw.line_items,
        )?;
        match raw.discount {
            Some(discount) => invoice.with_discount(discount),
            None => Ok(invoice),
        }
    }
}

impl GstInvoice {
    /// Create a validated invoice
    ///
    /// `seller` is a [`SellerRegistration`]; pass a [`Gstin`] for a regular taxpayer. `buyer` is a
    /// [`Recipient`]; pass a [`Gstin`] for a registered buyer.
    ///
    /// # Errors
    ///
    /// [`InvoiceError::InvalidInvoiceNumber`] or [`InvoiceError::EmptyInvoice`].
    pub fn new(
        invoice_number: impl Into<String>,
        invoice_date: NaiveDate,
        seller: impl Into<SellerRegistration>,
        buyer: impl Into<Recipient>,
        line_items: Vec<GstLineItem>,
    ) -> Result<Self, InvoiceError> {
        let invoice_number = invoice_number.into();
        validate_invoice_number(&invoice_number)?;

        if line_items.is_empty() {
            return Err(InvoiceError::EmptyInvoice);
        }

        Ok(Self {
            invoice_number,
            invoice_date,
            seller: seller.into(),
            buyer: buyer.into(),
            line_items,
            discount: None,
        })
    }

    /// The invoice with `discount` taken off its subtotal, before tax
    ///
    /// The discount is shared across the lines in proportion to their value after their own
    /// discounts, and each line is taxed on what is left, so lines at different rates each pay
    /// less tax.
    ///
    /// # Errors
    ///
    /// [`InvoiceError::InvalidDiscount`] if the discount is out of range or more than the
    /// [`GstInvoice::subtotal`].
    ///
    /// # Example
    ///
    /// ```
    /// use accounting_core::gst::invoice::{Discount, GstDocument, GstInvoice, GstLineItem, Gstin};
    /// use bigdecimal::BigDecimal;
    /// use chrono::NaiveDate;
    ///
    /// # fn main() -> Result<(), accounting_core::gst::invoice::InvoiceError> {
    /// let item = GstLineItem::new("998314", "IT consulting", BigDecimal::from(10),
    ///     BigDecimal::from(1500), BigDecimal::from(18))?;
    /// let invoice = GstInvoice::new("INV-001", NaiveDate::from_ymd_opt(2024, 11, 15).unwrap(),
    ///     Gstin::parse("27AAPFU0939F1ZV")?, Gstin::parse("27AAPFU0939F2ZU")?, vec![item])?
    ///     .with_discount(Discount::Amount(BigDecimal::from(1000)))?;
    ///
    /// assert_eq!(invoice.subtotal(), BigDecimal::from(15000));
    /// let breakdown = invoice.breakdown()?;
    /// assert_eq!(breakdown.taxable_value, BigDecimal::from(14000));
    /// assert_eq!(breakdown.total, BigDecimal::from(16520));
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_discount(self, discount: Discount) -> Result<Self, InvoiceError> {
        let invoice = Self {
            discount: Some(discount),
            ..self
        };
        invoice
            .check_discount()
            .map_err(InvoiceError::InvalidDiscount)?;
        Ok(invoice)
    }

    /// Sum of the lines after their own discounts, before the invoice discount; see
    /// [`Document::subtotal`]
    #[must_use]
    pub fn subtotal(&self) -> BigDecimal {
        Document::subtotal(self)
    }

    /// Rupees the invoice discount takes off the subtotal; see [`Document::discount_amount`]
    #[must_use]
    pub fn discount_amount(&self) -> BigDecimal {
        Document::discount_amount(self)
    }

    /// Whether the place of supply is in a different state from the seller's registration
    #[must_use]
    pub fn is_inter_state(&self) -> bool {
        GstDocument::is_inter_state(self)
    }

    /// Whether this is a bill of supply: its seller, under composition or not registered, may
    /// not charge tax (Rule 49 of the CGST Rules)
    #[must_use]
    pub fn is_bill_of_supply(&self) -> bool {
        GstDocument::is_bill_of_supply(self)
    }

    /// The seller's GSTIN; `None` when it is not registered
    #[must_use]
    pub fn seller_gstin(&self) -> Option<&Gstin> {
        GstDocument::seller_gstin(self)
    }

    /// Tax breakdown for each line, in order
    ///
    /// # Errors
    ///
    /// The first error from [`GstLineItem::breakdown`].
    pub fn line_breakdowns(&self) -> Result<Vec<GstBreakdown>, InvoiceError> {
        GstDocument::line_breakdowns(self)
    }

    /// Tax breakdown summed across all lines
    ///
    /// # Errors
    ///
    /// The first error from [`GstLineItem::breakdown`].
    pub fn breakdown(&self) -> Result<GstBreakdown, InvoiceError> {
        GstDocument::breakdown(self)
    }

    /// Tax a composition seller owes on this invoice; see [`GstDocument::composition_tax`]
    ///
    /// # Errors
    ///
    /// The first error from [`GstInvoice::breakdown`].
    ///
    /// # Example
    ///
    /// ```
    /// use accounting_core::gst::invoice::{
    ///     CompositionRate, GstInvoice, GstLineItem, Gstin, SellerRegistration,
    /// };
    /// use bigdecimal::BigDecimal;
    /// use chrono::NaiveDate;
    ///
    /// # fn main() -> Result<(), accounting_core::gst::invoice::InvoiceError> {
    /// let seller = SellerRegistration::Composition {
    ///     gstin: Gstin::parse("27AAPFU0939F1ZV")?,
    ///     rate: CompositionRate::TraderOrManufacturer,
    /// };
    /// let item = GstLineItem::new("7010", "Glass jars", BigDecimal::from(100),
    ///     BigDecimal::from(45), BigDecimal::from(0))?;
    /// let bill = GstInvoice::new("BOS-001", NaiveDate::from_ymd_opt(2025, 4, 1).unwrap(),
    ///     seller, Gstin::parse("27AAPFU0939F2ZU")?, vec![item])?;
    ///
    /// assert!(bill.is_bill_of_supply());
    /// assert_eq!(bill.breakdown()?.total, BigDecimal::from(4500));
    /// // 1% of the turnover, owed by the seller, not charged to the buyer
    /// assert_eq!(bill.composition_tax()?, Some(BigDecimal::from(45)));
    /// # Ok(())
    /// # }
    /// ```
    pub fn composition_tax(&self) -> Result<Option<BigDecimal>, InvoiceError> {
        GstDocument::composition_tax(self)
    }

    /// How the invoice is reported in GSTR-1; `None` for a bill of supply, which GSTR-1 doesn't
    /// report
    ///
    /// A supply to a registered buyer is B2B. A supply to an unregistered buyer is B2CL when it is
    /// inter-state and its value, tax included, is more than [`b2cl_threshold`] for its date;
    /// otherwise it is B2CS.
    ///
    /// # Errors
    ///
    /// The first error from [`GstLineItem::breakdown`].
    pub fn supply_kind(&self) -> Result<Option<SupplyKind>, InvoiceError> {
        if self.is_bill_of_supply() {
            return Ok(None);
        }
        Ok(Some(supply_kind_for(self, &self.breakdown()?.total)))
    }
}

impl Document for GstInvoice {
    type Line = GstLineItem;
    type Regime = GstRegime;
    type Error = InvoiceError;

    fn number(&self) -> &str {
        &self.invoice_number
    }

    fn date(&self) -> NaiveDate {
        self.invoice_date
    }

    fn lines(&self) -> &[GstLineItem] {
        &self.line_items
    }

    fn document_discount(&self) -> Option<&Discount> {
        self.discount.as_ref()
    }

    fn regime(&self) -> GstRegime {
        gst_regime(self)
    }
}

impl GstDocument for GstInvoice {
    fn seller(&self) -> &SellerRegistration {
        &self.seller
    }

    fn buyer(&self) -> &Recipient {
        &self.buyer
    }
}

/// The GST regime for `document`: IGST when its supply is inter-state, CGST + SGST otherwise
pub(super) fn gst_regime(document: &dyn GstDocument) -> GstRegime {
    GstRegime {
        inter_state: document.is_inter_state(),
    }
}

/// A GST document a seller issues to a buyer: a [`GstInvoice`] or a
/// [`GstCreditNote`](super::GstCreditNote)
///
/// The pricing it shares with every document (subtotal, discount, line taxes) comes from
/// [`Document`], under the [`GstRegime`] its supply calls for. This trait adds the parties,
/// whether the supply is inter-state, and the GST view of the breakdowns.
pub trait GstDocument:
    Document<Line = GstLineItem, Regime = GstRegime, Error = InvoiceError>
{
    /// Date of the supply the document's rates were charged on: its own date for an invoice, the
    /// original invoice's for a credit note, which reverses tax at the rates the invoice charged
    fn supply_date(&self) -> NaiveDate {
        self.date()
    }

    /// Supplier and its registration
    fn seller(&self) -> &SellerRegistration;

    /// Supplier's GSTIN; `None` when it is not registered
    fn seller_gstin(&self) -> Option<&Gstin> {
        self.seller().gstin()
    }

    /// State code the supplier supplies from: its GSTIN's state, or the state an unregistered
    /// seller names
    fn seller_state(&self) -> &str {
        self.seller().state()
    }

    /// Whether the document is a bill of supply: its seller may not charge tax
    fn is_bill_of_supply(&self) -> bool {
        !self.seller().charges_tax()
    }

    /// Recipient: a registered buyer's GSTIN, or an unregistered buyer's place of supply
    fn buyer(&self) -> &Recipient;

    /// The document's lines; the same as [`Document::lines`]
    fn line_items(&self) -> &[GstLineItem] {
        self.lines()
    }

    /// Whether the place of supply is in a different state from the seller's
    fn is_inter_state(&self) -> bool {
        self.seller_state() != self.buyer().place_of_supply()
    }

    /// GST breakdown for each line, in order
    ///
    /// Each line is taxed on its value after its own discount, less its share of the
    /// [`Document::document_discount`].
    ///
    /// # Errors
    ///
    /// [`InvoiceError::InvalidDiscount`] if the [`Document::document_discount`] no longer fits
    /// the subtotal, such as after its lines were edited, or the first error from
    /// [`GstLineItem::breakdown_on`].
    fn line_breakdowns(&self) -> Result<Vec<GstBreakdown>, InvoiceError> {
        Ok(self
            .line_tax_breakdowns()?
            .iter()
            .map(GstBreakdown::from)
            .collect())
    }

    /// GST breakdown summed across all lines
    ///
    /// # Errors
    ///
    /// The first error from [`GstLineItem::breakdown`].
    fn breakdown(&self) -> Result<GstBreakdown, InvoiceError> {
        Ok(GstBreakdown::from(&self.tax_breakdown()?))
    }

    /// Tax a composition seller owes on this document's turnover: its
    /// [`CompositionRate`](super::CompositionRate) of the taxable value after discounts, rounded
    /// to paise; `None` unless the seller is under composition
    ///
    /// The seller pays it itself, collecting none from the buyer (Section 10 of the CGST Act). A
    /// credit note's is the same rate of the value it credits, so it reverses its invoice's
    /// pro rata.
    ///
    /// # Errors
    ///
    /// The first error from [`GstDocument::breakdown`].
    fn composition_tax(&self) -> Result<Option<BigDecimal>, InvoiceError> {
        let Some(rate) = self.seller().composition_rate() else {
            return Ok(None);
        };
        let taxable_value = self.breakdown()?.taxable_value;
        Ok(Some(round_money(&percent_of(
            &taxable_value,
            &rate.percent(),
        ))))
    }
}

/// Whether `item` charges tax on `document` although the document is a bill of supply, whose
/// seller may not charge any (Rule 49 of the CGST Rules)
pub(super) fn taxes_bill_of_supply(document: &dyn GstDocument, item: &GstLineItem) -> bool {
    document.is_bill_of_supply() && !item.gst_rate.is_zero()
}

/// Index of the first line that charges tax on a bill of supply, if any
pub(super) fn taxed_line_on_bill_of_supply(document: &dyn GstDocument) -> Option<usize> {
    document
        .line_items()
        .iter()
        .position(|item| taxes_bill_of_supply(document, item))
}

/// Whether `document` is a composition seller's supply to another state, which Section 10(2)(c)
/// of the CGST Act, and Notification 2/2019-Central Tax (Rate) for services, bar
pub(super) fn is_composition_inter_state(document: &dyn GstDocument) -> bool {
    document.seller().composition_rate().is_some() && document.is_inter_state()
}

/// [`GstInvoice::supply_kind`] for an invoice whose value, tax included, is already known
pub(crate) fn supply_kind_for(invoice: &GstInvoice, invoice_value: &BigDecimal) -> SupplyKind {
    if invoice.buyer.is_registered() {
        SupplyKind::B2b
    } else if invoice.is_inter_state() && *invoice_value > b2cl_threshold(invoice.invoice_date) {
        SupplyKind::B2cl
    } else {
        SupplyKind::B2cs
    }
}

/// Check an invoice number against Rule 46: unique per financial year (not checked here), at
/// most 16 characters, and only letters, digits, `-` and `/`
pub(in crate::gst) fn validate_invoice_number(invoice_number: &str) -> Result<(), InvoiceError> {
    invoice_number_error(invoice_number).map_or(Ok(()), |reason| {
        Err(InvoiceError::InvalidInvoiceNumber {
            value: invoice_number.to_string(),
            reason,
        })
    })
}

/// The first Rule 46 check an invoice number fails, if any
pub(in crate::gst) fn invoice_number_error(invoice_number: &str) -> Option<InvoiceNumberError> {
    if invoice_number.is_empty() || invoice_number.len() > INVOICE_NUMBER_MAX_LEN {
        Some(InvoiceNumberError::Length)
    } else if !invoice_number
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '/')
    {
        Some(InvoiceNumberError::Characters)
    } else {
        None
    }
}

/// Why an invoice number was rejected
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvoiceNumberError {
    /// Empty or longer than 16 characters
    #[error("must be 1-{INVOICE_NUMBER_MAX_LEN} characters")]
    Length,
    /// Contains something other than letters, digits, `-` and `/`
    #[error("only letters, digits, '-' and '/' are allowed")]
    Characters,
}

/// Why a line item was rejected
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LineItemError {
    /// The description is empty or only whitespace
    #[error("description cannot be empty")]
    EmptyDescription,
    /// The quantity is zero or negative
    #[error("quantity must be positive")]
    NonPositiveQuantity,
    /// The unit price is negative
    #[error("unit price cannot be negative")]
    NegativeUnitPrice,
    /// The GST rate is outside 0-100
    #[error("GST rate must be between 0 and {MAX_GST_RATE}, got {0}")]
    RateOutOfRange(BigDecimal),
    /// An exempt or non-GST line carries a rate other than 0
    #[error("{treatment} lines must have a GST rate of 0, got {rate}")]
    RateOnUntaxedSupply {
        /// The line's treatment
        treatment: SupplyTreatment,
        /// The rate it carries
        rate: BigDecimal,
    },
    /// The line's discount is out of range or more than its value
    #[error("{0}")]
    InvalidDiscount(DiscountError),
}

impl From<LineError> for LineItemError {
    /// The GST line error for a rule every line shares
    fn from(error: LineError) -> Self {
        match error {
            LineError::EmptyDescription => Self::EmptyDescription,
            LineError::NonPositiveQuantity => Self::NonPositiveQuantity,
            LineError::NegativeUnitPrice => Self::NegativeUnitPrice,
            LineError::RateOutOfRange(rate) => Self::RateOutOfRange(rate),
            LineError::InvalidDiscount(discount) => Self::InvalidDiscount(discount),
        }
    }
}

/// Invoice-related errors
#[derive(Debug, thiserror::Error)]
pub enum InvoiceError {
    /// The GSTIN is malformed
    #[error("invalid GSTIN {value}: {reason}")]
    InvalidGstin {
        /// The value as given
        value: String,
        /// The first rule it breaks
        reason: GstinError,
    },
    /// The invoice number breaks Rule 46
    #[error("invalid invoice number {value}: {reason}")]
    InvalidInvoiceNumber {
        /// The value as given
        value: String,
        /// The first rule it breaks
        reason: InvoiceNumberError,
    },
    /// The place of supply is not a known two-digit state code
    #[error("invalid state code: {0}")]
    InvalidStateCode(String),
    /// The HSN/SAC code is not 4, 6 or 8 digits
    #[error("invalid HSN/SAC code: {0}")]
    InvalidHsnSac(String),
    /// The HSN/SAC code is well-formed but not in the master data
    #[error("HSN/SAC code {0} is not on the GST portal's HSN/SAC list")]
    UnknownHsnSac(String),
    /// The HSN/SAC code is in the master data, but no default rate has been checked for it or
    /// its headings
    #[error("no default GST rate is known for HSN/SAC code {0}; give the rate")]
    NoDefaultRate(String),
    /// A line item field is invalid
    #[error("invalid line item: {0}")]
    InvalidLineItem(LineItemError),
    /// The invoice has no line items
    #[error("an invoice needs at least one line item")]
    EmptyInvoice,
    /// The invoice's discount is out of range or more than its subtotal
    #[error("invalid invoice discount: {0}")]
    InvalidDiscount(#[from] DiscountError),
    /// A party's details can't be printed on the invoice
    #[error("invalid {role}: {reason}")]
    InvalidParty {
        /// Which party was rejected
        role: PartyRole,
        /// The first rule it breaks
        reason: PartyError,
    },
    /// A credit note is dated before the invoice it corrects
    #[error("credit note dated {note_date} is before its invoice dated {original_date}")]
    NoteBeforeOriginal {
        /// Date of the note
        note_date: NaiveDate,
        /// Date of the invoice it corrects
        original_date: NaiveDate,
    },
    /// A credit note's original supply kind can't apply to its buyer, such as B2B for an
    /// unregistered buyer
    #[error("a {kind} invoice can't have been issued to {buyer}")]
    OriginalKindMismatch {
        /// The supply kind the note records for its invoice
        kind: SupplyKind,
        /// The note's buyer
        buyer: Recipient,
    },
    /// A credit note credits more than the invoice it corrects was worth
    #[error("credit note total {credited} is more than its invoice's value {invoice_value}")]
    CreditExceedsInvoice {
        /// The note's total, tax included
        credited: BigDecimal,
        /// The invoice's value, tax included
        invoice_value: BigDecimal,
    },
    /// A line of a bill of supply charges tax, which its seller may not (Rule 49)
    #[error("line {}: a bill of supply can't charge tax", .line + 1)]
    TaxOnBillOfSupply {
        /// Index of the line
        line: usize,
    },
    /// A composition rate is not one of the scheme's
    #[error("{0}% is not a composition rate")]
    InvalidCompositionRate(BigDecimal),
    /// The GST rate is inconsistent
    #[error(transparent)]
    Gst(#[from] GstError),
}
