# Changelog

## Unreleased

### Breaking
- Changes made for the new purchase side:
  - `document::legs_to_entries` is generic over the new `Leg` trait, and its `account_for` may return any `Option<impl Into<String>>`. Calls with `PostingLeg` compile unchanged unless they name its type parameters.
  - `document::PostingError` has the new variant `NoAccount`, `DocumentError` the new variants `DebitExceedsBill`, `StatedTotalMismatch`, `DueBeforeDate`, `UnknownOrderLine` and `InvalidReceiptQuantity`, and `Error` the new variant `GstPurchase` (`india`), so exhaustive matches need new arms.
  - `DocumentError::NoteBeforeOriginal` now reads "note dated … is before the document it corrects, dated …", since debit notes raise it too.
- GST documents know their seller's registration, so composition and unregistered sellers can issue bills of supply (Rule 49):
  - `GstInvoice::seller_gstin: Gstin` and `GstCreditNote::seller_gstin` are now `seller: SellerRegistration` (`Regular(Gstin)`, `Composition { gstin, rate }` or `Unregistered { state }`). `GstInvoice::new` takes `impl Into<SellerRegistration>`, so passing a `Gstin` still builds a regular taxpayer's invoice. JSON saved with `seller_gstin` still deserialises.
  - `GstDocument` requires `seller()` instead of `seller_gstin()`. `seller_gstin()` is now a provided method returning `Option<&Gstin>`, beside the new `seller_state()`, `is_bill_of_supply()` and `composition_tax()`. `is_inter_state()` compares the seller's state, so it works without a GSTIN.
  - `GstInvoice::supply_kind` returns `Result<Option<SupplyKind>, _>`: `None` for a bill of supply, which GSTR-1 doesn't report.
  - `InvoiceAccounts` has two new public fields, `composition_tax_expense` and `composition_tax_payable` (set them with `with_composition_tax`), and `PostingError` the new variant `MissingCompositionAccounts`; `InvoiceAccounts::new` is unchanged.
  - `InvoicePrint` has three new public fields, `charges_tax`, `declaration` and `seller_state`, so struct literals must set them. Print JSON saved without them still deserialises, as charging tax.
  - `ComplianceIssue` and `InvoiceError` have new variants (see Added), so exhaustive matches on them need new arms.
  - `PartyError::UnexpectedGstin` now reads "… but the invoice names no GSTIN for it", since a seller can be unregistered too.
- The GST portal's whole HSN/SAC list is behind the new opt-in `hsn-catalog` feature (implies `india`), since it adds about 1.8 MB to the binary. With `india` alone, `HsnMaster::global` holds only the codes with checked rates, as before this release; `HsnMaster::lists_every_code` says which you have, and `validate_invoice` warns `UnknownHsnSac` only when the master lists every code. A master you deserialize yourself always lists every code.
- The published crate ships only `src`, `examples`, `tests`, `Cargo.toml`, `README.md`, `CHANGELOG.md` and licence files.
- GSTR-1's HSN summary cuts each row's description to the whole words that fit in 30 characters (`HSN_DESCRIPTION_MAX`), the most the portal's `desc` takes.
- The HSN/SAC master now holds the GST portal's whole list (about 22,500 codes, `src/gst/data/hsn_codes.json`, built by `scripts/build_hsn_codes.py`), not 83 common codes. The portal gives no rates, so `HsnSacEntry::gst_rate` is now `Option<BigDecimal>`: `Some` only for the hand-checked codes in `hsn_master.json`.
  - `HsnMaster::lookup` finds many more codes exactly, so a code that used to resolve to its heading may now resolve to itself (with no rate).
  - `HsnMaster::default_rate` takes the rate of the code or the nearest heading over it that has one.
  - `GstLineItem::with_default_rate` fails with the new `InvoiceError::NoDefaultRate` for a listed code with no checked rate on it or its headings.
  - `validate_invoice` compares a line's rate only against a code with a checked rate, so it stops warning `UnknownHsnSac` for any code on the portal's list.
  - `UnknownHsnSac` (the compliance issue and the `InvoiceError`) now reads "… is not on the GST portal's HSN/SAC list", saying what was checked rather than that the code is wrong.
- Indian tax support is now behind the opt-in `india` Cargo feature, so the default build is country-neutral (ledger, reports, reconciliation). Turn it on with `accounting-core = { version = "0.4", features = ["india"] }`. Without it:
  - the `gst` module (`gst::tax`, `gst::invoice`, `gst::returns`), `utils::formatting` (`format_inr`, `amount_in_words`) and their root re-exports (`GstInvoice`, `Gstin`, `HsnMaster`, `GstCalculator`, `Gstr1Return`, `ReturnPeriod`, ...) are not compiled;
  - `Error` has no `Gst`, `Invoice`, `Posting` or `Gstr1` variants;
  - `serde_json` is no longer a dependency.
- The `pdf` feature now turns on `india`.
- The ledger's tax patterns are country-neutral and stay in the core: `InvoiceWithGstParams` → `InvoiceWithTaxParams`, `BillPaymentWithGstParams` → `BillPaymentWithTaxParams`, `create_invoice_with_gst` → `create_invoice_with_tax`, `create_bill_payment_with_gst` → `create_bill_payment_with_tax`. The fields `gst_payable_account_id`, `gst_recoverable_account_id` and `gst_amount` are now `tax_payable_account_id`, `tax_recoverable_account_id` and `tax_amount`, and the entry memos read "tax" instead of "GST".
- The Indian modules moved under `gst`: `tax::` → `gst::tax::`, `invoice::` → `gst::invoice::` and `returns::` → `gst::returns::`. The crate-root re-exports (`GstInvoice`, `Gstr1Return`, ...) are unchanged. Paths to these modules elsewhere in this changelog are the old ones.
- GST invoices and credit notes are rebuilt on the new country-neutral `document` and `sales` modules; their amounts are unchanged:
  - `gst::invoice::CreditNote` is now `GstCreditNote`, so the core `sales::CreditNote` takes the plain name at the crate root.
  - `PostingLeg` comes from `document` and names legs in sales terms: `Receivable`, `Revenue` and `OutputTax(code)`. `PostingLeg::Sales` is `PostingLeg::Revenue`, `CgstOutput`, `SgstOutput` and `IgstOutput` are `PostingLeg::output_tax(CGST_CODE)` and so on, and `PostingLeg::ALL` is `gst::invoice::gst_legs()`. The entry memos are unchanged.
  - `InvoiceAccounts::sales` is now `revenue`, and `account_for` takes `&PostingLeg` and returns `Option<&str>`. `gst::invoice::PostingError` gains a `Posting` variant.
  - `GstDocument` now extends `document::Document`. `number`, `date`, `subtotal`, `discount_amount`, `check_discount` and `document_discount` moved there, so bring `Document` into scope to call them on a document; `GstInvoice` keeps inherent `subtotal` and `discount_amount`.
  - `Discount`, `DiscountError` and `apportion` moved to `document::discount` (still re-exported from `gst::invoice` and the crate root), and `Error::Discount` is always available.
  - `InvoiceValidationReport` is now an alias of `document::ValidationReport<ComplianceIssue>`, and `Severity` comes from `document`.
  - `gst::tax::round_to_paise`, `percent_of` and `PAISE_SCALE` are re-exports of the new `money` module.

### Added
- Purchases, compiled without any feature (`purchases`):
  - `PurchaseOrder<R, L>` and `GoodsReceipt`, which post nothing, and `Bill<R>` from a supplier, whose `PurchaseLine`s each name their own cost account and order line, and say whether their tax is recoverable. `Bill::to_entries(&PurchaseAccounts)` posts Cr payable, Dr each cost and Dr input tax per tax code, one entry per account and side. A bill may carry the supplier's rounded total (`with_stated_total`, at most `MAX_ROUND_OFF` away), with the difference posted to a round-off account.
  - `DebitNote<R>` against a bill (not dated before it, not worth more than it, recording an `OriginalBill`), which posts the reverse.
  - `match_bill` compares a bill with its order, the goods accepted and the earlier bills, within a `MatchTolerance`, and reports every `MatchIssue`; pass `None` for the receipts to match services against the order alone. `order_progress` gives the quantity accepted and billed per order line, and `same_bill` finds a bill entered twice.
  - `purchase_legs` and `purchase_entries` post any `PurchasePosting`, including tax the buyer owes itself under a reverse charge.
- GST purchases (`india` feature, `gst::purchases`):
  - `GstBill` from a regular, composition or unregistered supplier, with `GstBillLine`s carrying an `ItcEligibility` (`Eligible`, `Blocked(BlockedCredit)`, `NotForBusiness`, `ExemptSupplies`). Tax that can't be claimed, including the CGST and SGST of a state the buyer isn't registered in, is posted to the cost. `gst_purchase_accounts` names the accounts.
  - `GstPurchaseDebitNote`, the buyer's note against a bill, which records the supplier's own credit note with `with_supplier_credit_note`.
  - Reverse charge: `GstBill::under_reverse_charge`, `with_gst_reverse_charge` for its accounts, and `SelfInvoice` for unregistered suppliers (Rule 47A).
  - `itc_deadline` (Section 16(4)) and `unpaid_reversal` (Rule 37, 180 days), with `ItcAmount::reversal_entries` and `reclaim_entries`.
  - `validate_gst_bill` and `validate_gst_purchase_debit_note`, reporting `PurchaseIssue`s.
  - `GstPurchaseOrder`, a `PurchaseOrder` with GST lines, matched by the same `match_bill`.
  - Not covered yet: GSTR-3B's purchase tables, GSTR-2B matching, imports, cess and TDS.
- `patterns::create_supplier_payment` (Dr payable, Cr bank), and `document::{Leg, merge_entries}`.
- `purchase` and `gst_purchase` examples.
- Bills of supply from sellers who may not charge GST (`india` feature):
  - `SellerRegistration`, with `gstin()`, `state()`, `charges_tax()`, `composition_rate()` and `declaration()` (`COMPOSITION_DECLARATION`, Rule 5(1)(g), or `UNREGISTERED_DECLARATION`), and `CompositionRate` (`TraderOrManufacturer` 1%, `Restaurant` 5%, `Services` 6%; `TryFrom<&BigDecimal>` refuses other rates with `InvoiceError::InvalidCompositionRate`). Both are re-exported from `gst::invoice`, and `SellerRegistration` from the crate root too.
  - `GstInvoice::is_bill_of_supply` and `GstInvoice::composition_tax`: a composition seller's tax on its turnover, its rate of the taxable value after discounts, rounded to paise. `to_entries` posts it as Dr `composition_tax_expense` / Cr `composition_tax_payable` (memo `COMPOSITION_TAX_MEMO`); a credit note reverses it pro rata. An unregistered seller's bill posts only the receivable and revenue.
  - Compliance errors `ComplianceIssue::TaxOnBillOfSupply` (a line of a bill of supply carrying a rate) and `ComplianceIssue::CompositionInterStateSupply` (a composition seller supplying to another state, Section 10(2)(c)). The same-GSTIN rule runs only when the seller has a GSTIN, and a bill of supply's 0% lines are not compared with the HSN default rate.
  - `InvoicePrint::from_invoice` titles a bill of supply "Bill of Supply", sets `charges_tax` and `declaration` from the seller, prints an unregistered seller's state in place of its GSTIN, and refuses a taxed line on a bill of supply with `InvoiceError::TaxOnBillOfSupply`.
  - The PDF lays out a print that doesn't charge tax without the Taxable Value, GST and Tax columns, the Supply line and the tax summary, and prints its declaration at the top, under the title, where Rule 5(1)(g) puts a composition seller's.
  - `Gstr1Return::build` and `Gstr3bOutward::build` leave out bills of supply and the credit notes against them. CMP-08 and GSTR-4 are not built.
- `Gstr3bOutward::build(filer, period, invoices, credit_notes)`: GSTR-3B's Table 3.1 (outward supplies) from the same documents GSTR-1 takes, checked the same way. Rows (a) taxed lines with their IGST, CGST and SGST, (c) nil-rated and exempt, (e) non-GST; (b) zero-rated and (d) reverse charge stay zero. Credit notes are subtracted from their rows. `inter_state_unregistered` holds Table 3.2: the GST-charging lines of inter-state B2CL and B2CS documents summed per place of supply (`InterStateRow`). `Gstr3bOutward::to_json` writes Tables 3.1 and 3.2 in the GST portal's GSTR-3B schema (`ret_period`, `sup_details`, `inter_sup`), amounts rounded to paise as JSON numbers; negative rows are written as they are, for the filer to adjust.
- `HsnMaster::search(query, limit)`: codes starting with the digits typed, or whose description has every word typed, headings first.
- Country-neutral trade documents, compiled without any feature:
  - `document`: what every document shares. `LineItem` (a `DocumentLine`), `Discount`, and the `Document` trait, which gives a document its subtotal, discount and breakdowns through the one pricing engine `price_lines`. `TaxRegime` returns a `TaxBreakdown` of named `TaxComponent`s for a line; it ships with `NoTax` and `FlatRate` (one tax such as VAT at the line's rate), and `gst::tax::GstRegime` (CGST + SGST or IGST) with `india`. `PostingLeg` and `legs_to_entries` turn legs into journal entries. `validate_document` runs the rules every document shares (lines present, line fields, discount, future date, zero-value lines) into a `ValidationReport`; GST compliance runs the same rules.
  - `sales`: `Invoice<R>` to a customer and `CreditNote<R>` against it (not dated before it, not worth more than it, recording an `OriginalInvoice`), taxed under a regime `R`. `to_entries(&SalesAccounts)` posts an invoice as Dr receivable, Cr revenue and Cr output tax per tax code; a credit note posts the reverse. `sales_legs` and `sales_entries` do it for any breakdown.
  - `DocumentError` and `LineError`, both converted into `crate::Error`.
- `money::{round_money, percent_of, MONEY_SCALE}`: the crate's one rounding rule, now in the core.
- An `invoice` example and a `tests/sales.rs` integration test that run without features.
- A UPI QR code on the PDF: when the print model has a `upi_uri`, the payment block draws it as a vector QR code (error correction M) captioned "Scan to pay with any UPI app". It needs the new `qrcode` dependency, pulled in by the `pdf` feature. `PdfError` has a new `QrCode` variant for a link too long to encode.
- Payment details on invoices (`accounting_core::invoice::payment`): `PaymentDetails { payee_name, bank_name, account_number, ifsc, upi_id, amount_due }`, applied with `InvoicePrint::with_payment(details)`. Blank fields are unset, the payee defaults to the seller, and details with no bank or UPI field print nothing. `InvoicePrint` gains `payment`, `upi_uri` and `total_amount` (the unformatted total). `upi_uri(upi_id, payee_name, amount, note)` builds a percent-encoded `upi://pay` link with a two-decimal amount; the print model carries one for the amount due (`amount_due`, or the invoice total when unset) when there is a UPI ID and that amount is above zero. The PDF prints a "Payment details" block between the notes and the terms on the last page.
- Print-only invoice details: `InvoiceDetails { due_date, reference, ship_to, notes }`, applied with `InvoicePrint::with_details(&details)`. `InvoicePrint` gains `due_date` (`dd-mm-yyyy`), `reference`, `ship_to` and `notes`, all empty from `from_invoice`; blank references and notes are left out. The PDF prints the due date and reference with the invoice details, a "Ship To" block beside "Bill To" when there is a delivery address (its GSTIN only when it has one), and the notes above the terms on the last page. `PdfError::TermsTooLong` now counts the notes and terms together.
- Units on invoice lines: `GstLineItem::unit: Option<String>` (free text, set with `with_unit`; a blank unit is none). The printed quantity reads `5 BKT` when a line has a unit, and GSTR-1's HSN summary reports it as the unit quantity code, grouping rows by HSN/SAC code, unit and rate so quantities in different units are never added. Goods without a unit still report `OTH`, and services `NA`.
- GST state names (`accounting_core::invoice::state`): `GST_STATES` lists every state code the GST portal uses with its name (01 Jammu and Kashmir to 38 Ladakh, 97 Other Territory, 99 Centre Jurisdiction). `state_name(code)` looks a code up, and `state_label(code)` prints it as `29 - Karnataka`, or the bare code when it names no state.
- `tax::round_to_paise` and `tax::PAISE_SCALE`: money rounding to the paisa, half-up (0.025 becomes 0.03). This is the one rounding rule in the crate.
- Invoice compliance checks (`accounting_core::invoice::validation`):
  - `validate_invoice(&invoice, as_of, &HsnMaster)` returns an `InvoiceValidationReport` listing every `ComplianceIssue` it finds, each with a `Severity`. Use `is_compliant()`, `errors()` and `warnings()` to read it.
  - Errors: invalid invoice number, no line items, a missing or malformed HSN/SAC code, invalid line fields (empty description, negative price, non-positive quantity, rate outside 0-100), a date after `as_of`, and the same seller and buyer GSTIN.
  - Warnings:
    - an HSN/SAC code the master doesn't know
    - a rate that differs from the default for its exact code. This is not checked when the code only matches a fallback heading, when the line already has a field error, or before `HsnMaster::effective_from`.
    - a line whose taxable value rounds to zero paise, including a zero unit price
  - `validate_invoice` is pure: the caller passes the date to check against and the HSN/SAC master to compare with, usually `HsnMaster::global()`.
- Invoice ledger posting (`accounting_core::invoice::posting`):
  - `GstInvoice::to_entries(&InvoiceAccounts)` posts the invoice as Dr receivable = total, Cr sales = taxable value, and Cr CGST/SGST or IGST output for the tax. The posting balances by construction.
  - `to_entries` refuses an invoice that breaks an error-severity compliance rule and returns the new `PostingError`:
    - It checks the invoice as of its own date, so the future-date rule doesn't apply. Warnings don't block the posting.
    - `NotCompliant` carries the errors, and `NothingToPost` means the invoice total is zero.
  - `posting_legs` maps a `GstBreakdown` onto the `PostingLeg`s and leaves out zero legs.

- Indian amount formatting (`accounting_core::utils::formatting`):
  - `format_inr` rounds to the paisa and groups digits the Indian way: `12,34,567.89`.
  - `amount_in_words` spells an amount out in crore, lakh and thousand, for example "Rupees Twelve Lakh Fifty Thousand and Fifty Paise Only".
- A printable view of an invoice (`accounting_core::invoice::print`):
  - `InvoicePrint::from_invoice(&invoice, &InvoiceParties)` is pure. It returns everything a printed tax invoice shows, with every amount formatted: title, number, date (`dd-mm-yyyy`), place of supply, the parties, one `PrintRow` per line, the CGST/SGST or IGST `TaxLine`s, the totals and the total in words. It serialises to JSON as is.
  - `InvoiceParty` holds a name, address lines and a GSTIN, and `InvoiceParties` pairs a seller with a buyer. `GstInvoice` is unchanged: the parties are passed alongside it. A party with an empty name, or whose GSTIN is not the one on the invoice, is refused with `InvoiceError::InvalidParty { role: PartyRole, reason: PartyError }`.
  - `paginate_rows(&rows, RowCapacity)` splits the item rows into pages. It adds an empty last page when the totals would not fit below the last rows.
- PDF export behind the new `pdf` cargo feature (`accounting_core::invoice::pdf`). The feature pulls in `printpdf` 0.12 with its PNG and JPEG decoders, which needs Rust 1.88; the crate without the feature still builds on 1.82.
  - `GstInvoice::to_pdf(&InvoiceParties, &PdfOptions)` and `render_pdf(&InvoicePrint, &PdfOptions)` return A4 PDF bytes.
    - The page has the logo if one is given, the seller and the invoice details, the buyer, the item table and the tax summary with the total in words.
    - It ends with any terms, a signature line, and page numbers with any footer note the caller sets.
  - Item tables longer than a page continue on further pages. A description too long for its column is cut short with an ellipsis; a number too wide for its column is set in a smaller size, never cut.
  - `PdfOptions` sets the font, currency label, terms, footer note and logo.
    - `PdfFont::Builtin` (the default) uses standard Helvetica and labels amounts `Rs.`.
    - `PdfFont::Custom { regular, bold }` embeds a TrueType or OpenType font. Use it with a currency label of `₹`, or for names in an Indian script.
    - `logo: Option<Vec<u8>>` takes PNG or JPEG bytes, drawn at the top left and scaled to fit its box. With no logo (the default) nothing is drawn there and the seller block starts at the left margin.
  - `PdfError` is the error type, and it converts into `accounting_core::Error::Pdf`. Its variants:
    - `InvalidFont` for font bytes that don't parse.
    - `InvalidLogo` for logo bytes that aren't a PNG or JPEG image.
    - `MissingGlyph` for a character the font can't draw. Every character on the page is checked, including the renderer's own labels.
    - `TermsTooLong` for terms that don't fit below the totals on one page, since the totals, terms and signature always share a page.
    - `Invoice` for an invalid invoice or parties.
  - New example: `cargo run --example gst_invoice_pdf --features pdf [font.ttf]`.
- GSTR-1 aggregation and export (`accounting_core::returns`):
  - `Gstr1Return::build(&filer, ReturnPeriod, &invoices, &HsnMaster)` is pure. It aggregates a filer's B2B invoices for one month into:
    - Table 4A (`b2b`): one `B2bParty` per buyer GSTIN, with each `B2bInvoice` split into one `B2bItem` per GST rate. 18 and 18.00 count as one rate.
    - Table 12 (`hsn.hsn_b2b`): one `HsnRow` per HSN/SAC code and rate. The description comes from the HSN/SAC master, or from the first line if the master lacks the code, Goods (HSN codes) report their summed quantity with the unit `OTH` (`GOODS_UQC`), since line items carry no unit. Services (SAC codes, which start with `99`) report the unit `NA` (`SERVICES_UQC`) with a quantity of 0, as the portal expects.
    - Table 13 (`doc_issue`): one series of invoices for outward supply, from the first to the last invoice by date and number.
  - Output is ordered by buyer GSTIN, invoice date and number, and rate, whatever the input order. Trailing digits in invoice numbers compare as numbers, so `INV-9` comes before `INV-10`.
  - `build` refuses an invoice from another seller (`SellerMismatch`), dated outside the period (`OutsidePeriod`), or that breaks an error-severity compliance rule as of its own date (`NotCompliant`, with the issues). It also refuses a number that another invoice has, ignoring case (`DuplicateInvoiceNumber`). Warnings don't block the return.
  - `Gstr1Return::to_json` writes the GST portal's offline-tool schema: short keys (`gstin`, `fp`, `ctin`, `inum`, `idt`, `val`, `pos`, `itms`, `itm_det`, `txval`, `iamt`, `camt`, `samt`, `csamt`, ...), dates as `dd-mm-yyyy`, and amounts as JSON numbers rounded to paise.
  - `ReturnPeriod` is a month from 2017 onwards, written `MMYYYY`.
  - `Gstr1Error` is the error type, and it converts into `accounting_core::Error::Gstr1`.
  - Not covered yet: supplies through an e-commerce operator, exports, debit notes, and amendments. Credit notes are covered below.
  - New example: `cargo run --example gstr1_export`.
- Invoices to unregistered buyers, and B2CL in GSTR-1:
  - `Recipient` names who an invoice is issued to: `Registered(Gstin)`, or `Unregistered { place_of_supply: StateCode }` for a B2C supply. `GstInvoice::new` takes `impl Into<Recipient>`, so passing a `Gstin` still works.
  - `StateCode` is a validated two-digit place-of-supply code: `01`-`38` or `97` (other territory). It refuses `99` (centre jurisdiction), which a GSTIN may start with but which is never a place of supply.
  - `GstInvoice::is_inter_state` compares the seller's state with the place of supply, so an unregistered buyer in another state is charged IGST.
  - `GstInvoice::supply_kind` classifies an invoice as `SupplyKind::B2b`, `B2cl` or `B2cs`. A supply is B2CL when it goes to an unregistered buyer, is inter-state, and has a value (tax included) above `b2cl_threshold(date)`. That threshold is ₹1,00,000 (`B2CL_THRESHOLD_RUPEES`) from 1 August 2024 (`b2cl_threshold_revised_from`), and ₹2,50,000 before that.
  - `InvoiceParty::unregistered(name, address)` builds a buyer without a GSTIN. Its print model leaves out `gstin`, and the PDF prints `GSTIN: Unregistered`. The PDF also leaves out the default "E-Invoice Ready" footer note for such a buyer, because e-invoicing applies only to B2B. A custom `footer_note` is still printed.
  - GSTR-1 gets Table 5 (`b2cl`): one `B2clPlace` per place of supply, holding `B2clInvoice`s with IGST-only `B2clItem`s (`rt`, `txval`, `iamt`, `csamt`). Their HSN rows go to the new `hsn.hsn_b2c` tab (`HsnSummary::b2c`), and they join the one Table 13 series.
- B2CS in GSTR-1 and walk-in buyers:
  - GSTR-1 gets Table 7 (`b2cs`): one `B2csRow` per place of supply and rate, summing every B2CS line. Each row carries `sply_ty` (`SupplyType::Intra` or `Inter`), `typ` `OE` (`B2csType::OtherThanEcommerce`), `pos`, `rt` and `txval`, plus `camt` and `samt` for an intra-state row or `iamt` for an inter-state one, and `csamt`. B2CS lines join B2CL lines in `hsn.hsn_b2c`, and their invoices join the one Table 13 series.
  - GSTR-1 gets Table 8 (`nil`) for B2C invoices: the 0% lines of B2CL and B2CS invoices leave Tables 5 and 7 and are summed into one `NilRow` per `NilSupplyType` (`INTRB2C`, `INTRAB2C`) as `nil_amt`, with `expt_amt` and `ngsup_amt` filled from each line's treatment (see below). The lines stay in `hsn_b2c`, and a B2CL invoice keeps its whole value as `val` but lists only its taxable rates; one with no taxable line is left out of `b2cl`.
  - Rule 46: an unregistered buyer's name and address are required on an invoice whose taxable value is ₹50,000 (`UNREGISTERED_DETAILS_THRESHOLD_RUPEES`) or more, and optional below it. `InvoiceParty::walk_in()` is a buyer with neither (`InvoiceParty::has_name` tells), and the PDF prints it as "Walk-in customer". From the threshold, a missing name gives `PartyError::EmptyName` and a missing address the new `PartyError::MissingAddress`.
- Exempt and non-GST supplies:
  - `SupplyTreatment` (`Taxable`, the default; `Exempt`; `NonGst`) on the new `GstLineItem::treatment` field says whether GST applies to a line. A taxable line at 0% is nil-rated. `GstLineItem::exempt` and `GstLineItem::non_gst` build lines at a rate of 0, and `GstLineItem::charges_gst` tells whether a line is taxable above 0%. JSON without `treatment` still loads as taxable.
  - An exempt or non-GST line with any other rate is refused with `LineItemError::RateOnUntaxedSupply { treatment, rate }`. Such lines no longer draw a `RateDiffersFromHsnDefault` warning.
  - Table 8 covers B2B invoices too (`NilSupplyType::InterB2b` / `IntraB2b`, `INTRB2B` / `INTRAB2B`) and sums each untaxed line into `nil_amt`, `expt_amt` or `ngsup_amt` by its treatment. A B2B invoice lists only its taxed rates in `b2b`, keeping its whole value, and one with no taxed line appears only in Table 8.
  - The print model and PDF show `EXEMPT_RATE_LABEL` ("Exempt") or `NON_GST_RATE_LABEL` ("Non-GST") in the rate column, and the title is `BILL_OF_SUPPLY_TITLE` ("Bill of Supply", Rule 49) when every line is exempt or non-GST. An invoice with any taxable line, nil-rated included, stays a "Tax Invoice".
- `Gstin` implements `PartialOrd` and `Ord`.
- `HsnSacKind::of_code` tells goods from services by chapter: SAC codes start with `99`.
- Credit notes (`accounting_core::invoice::note`), Section 34 of the CGST Act:
  - `CreditNote::new(&invoice, number, date, lines)` builds a note that reduces an invoice's value or tax: goods returned, a discount, or over-billing. It takes the invoice's seller and buyer, and records the invoice as an `OriginalInvoice` (number, date, `SupplyKind` and value with tax). Its lines are what is credited.
  - Construction and deserialising refuse a note number that breaks Rule 53 (the invoice-number rules), no lines (`EmptyInvoice`), a note dated before its invoice (the new `InvoiceError::NoteBeforeOriginal`), an original supply kind its buyer can't have, such as B2B for an unregistered buyer (the new `InvoiceError::OriginalKindMismatch`), and a note whose total, tax included, is more than its invoice's value (the new `InvoiceError::CreditExceedsInvoice`). The cap is on the whole note; its lines are not matched against the invoice's, and several notes against one invoice are not added up.
  - `GstDocument` is a new trait, implemented by `GstInvoice` and `CreditNote`, that holds the tax arithmetic they share: `is_inter_state`, `line_breakdowns` and `breakdown`. `GstInvoice`'s methods of those names are unchanged.
  - `validate_credit_note(&note, as_of, &HsnMaster)` runs the invoice rules and four of its own, all errors: `ComplianceIssue::NoteBeforeOriginal`, `ComplianceIssue::OriginalKindMismatch` for a note whose buyer was edited to one its original supply kind can't have, `ComplianceIssue::CreditExceedsInvoice` for a note edited past its invoice's value, and `ComplianceIssue::CreditNoteTooLate` for a note issued after `credit_note_deadline(invoice_date)`, 30 November after the end of the invoice's financial year. The Act also ends the window when the annual return is filed, if that is earlier; that date is not checked.
  - `CreditNote::to_entries(&InvoiceAccounts)` posts the reverse of an invoice: Dr sales (pass a sales returns account to keep them apart), Dr CGST/SGST or IGST output, Cr receivable. It refuses a non-compliant note like `GstInvoice::to_entries`.
  - `GstBreakdown::negated` flips the sign of every amount.
  - `GstDocument::supply_date` is the date a document's rates were charged on: an invoice's own date, or a credit note's original invoice date. The HSN/SAC rate warning compares a credit note's rates as of that date.
  - GSTR-1 reports credit notes by the supply kind of their invoice. Notes against B2B invoices go to Table 9B `cdnr`, one `CdnrParty` per buyer GSTIN with `CdnrNote`s (`ntty` `C`, `nt_num`, `nt_dt`, `pos`, `rchrg`, `inv_typ`, `val`, `itms`). Notes against B2CL invoices go to `cdnur` as `CdnurNote`s with `typ` `B2CL` and IGST-only items. Notes against B2CS invoices are subtracted from their Table 7 row, which may go negative. Like an invoice, a note lists only its taxed rates, and one with no taxed line has no Table 9B entry.
  - Every credit note is subtracted from Table 8 (its untaxed lines) and from the HSN summary tab of its supply kind, quantity included. Table 13 lists the notes as their own series, doc 5 `Credit Note` (`CREDIT_NOTES_DOC_TYPE`).
  - `Gstr1Return::build` checks credit notes like invoices: issued by the filer, dated in the period, compliant as of their own date, and with numbers unique among the notes ignoring case (a note may share a number with an invoice). A failure is the new `Gstr1Error::InvalidCreditNote { note_number, reason: DocumentProblem }`.
  - The `gstr1_export` example adds a credit note for a returned laptop.
- Discounts before tax (`accounting_core::invoice::discount`), which reduce the taxable value under Section 15(3) of the CGST Act:
  - `Discount` is `Percent(rate)` or `Amount(rupees)`, and serialises as `{"percent": "10"}` or `{"amount": "500"}`. `Discount::amount_off(&base)` gives the rupees off, rounded to paise. `Discount::check(&base)` refuses a percentage outside 0-100, a negative amount, or an amount above the base, each as a `DiscountError` variant.
  - `GstLineItem::with_discount(discount)` sets a line discount, which comes off quantity x unit price. `gross_value()` is quantity x unit price, `discount_amount()` is the rupees off, and `taxable_value()` is what is left. A line whose discount doesn't fit is refused with `LineItemError::InvalidDiscount`.
  - `GstInvoice::with_discount(discount)` sets a discount off the subtotal, which is refused with the new `InvoiceError::InvalidDiscount` when it doesn't fit. `GstDocument` gains `document_discount`, `subtotal` (the sum of the lines after their own discounts), `discount_amount` and `check_discount`. `line_breakdowns` shares the discount across the lines by value with the new `apportion(total, bases)`, and taxes each line on what is left; it refuses a discount edited past the subtotal with `InvoiceError::InvalidDiscount`. `Discount::amount_off` never takes off more than its base. Lines at different rates are each taxed on their share. GSTR-1, the ledger posting, the B2CL threshold and the Rule 46 check all see the discounted values. A credit note has no subtotal discount, but its lines may carry their own.
  - `validate_invoice` reports a discount that was edited past the subtotal as the new error `ComplianceIssue::InvalidDiscount`. A line whose own discount doesn't fit is still compared with its HSN default rate, so the `RateDiffersFromHsnDefault` warning isn't hidden by the discount error.
  - Each `PrintRow` has `discount`, the line discount in rupees. Its `taxable_value` is what tax is charged on, as Rule 46 asks: the line after its own discount and its share of the invoice discount. So each row's `taxable_value` plus `tax` is its `amount`, and the rows add up to the total taxable value.
  - `InvoicePrint` has `subtotal`, `discount` and `discount_label` (`DISCOUNT_LABEL`, with the rate of a percentage discount, as in "Discount (10%)"). `taxable_value` is the total after the discount and before tax. `has_line_discounts()` and `shows_subtotal()` tell a renderer what to show. A discount of zero, such as `Percent(0)`, is printed as no discount.
  - The PDF adds a "Disc." column only when a line has a discount; the description column gives up the width. The totals show "Subtotal" when there is any discount, and the invoice discount as a negative amount, before "Taxable Value". An invoice without discounts prints as before.
  - The `gst_invoice` and `gst_invoice_pdf` examples add a line discount and an invoice discount.
### Fixed
- HSN master corrections under GST 2.0:
  - Chena and paneer are nil-rated whether loose or pre-packaged, so the new `040610` defaults to 0%. Other fresh cheese under `040610` is 5%, and its line needs an explicit rate. `0406` is now cheese only, still at 5%.
  - The cheese subheadings have their own 5% entries: `040620` (grated or powdered), `040630` (processed), `040640` (blue-veined) and `040690` (other). A line with one of these codes now gets the exact-code rate check in `validate_invoice`.
  - Sunglasses stay at 18%, so the new `900410` defaults to 18%. `9004` now describes corrective spectacles and goggles at 5%.
  - `220210` also covers flavoured waters, as the HS 2022 description says.
  - `hsn_master.json` lists the notifications and references its data was checked against under `sources`.
- GST amounts are rounded to paise, so fractions of a paisa no longer reach the ledger. Before, one unit at 0.99 at 5% intra-state gave CGST = SGST = 0.02475, and `to_entries` posted a receivable of 1.0395.
  - `GstCalculation::calculate` rounds the base amount and each of CGST, SGST and IGST with `round_to_paise`.
    - The total tax is the sum of the rounded components, and the total is the base plus the tax.
    - CGST and SGST stay equal on an intra-state rate.
    - Every amount has 2 decimal places, so it displays and serialises as, for example, `90.00` instead of `90`. Zero still prints as `0`, which is how `bigdecimal` formats it. Numeric comparisons are unaffected.
  - Invoices round per line. Each line's breakdown is rounded, and the invoice breakdown is the sum of the rounded lines, as the e-invoice schema expects.
  - `GstCalculation::reverse_calculate` used to carry up to 100 digits. It now rounds the given total to paise and returns exactly that total, with base + tax adding up to it, so the result can be posted against the amount actually received. The tax is calculated forward with CGST = SGST, and the base absorbs the rounding. At every GST slab the base is within a paisa of the exact division.
  - `percent_of` is unchanged and still exact.
- The cash flow statement now classifies a ledger built on `STANDARD_CHART`. Before, `classify_cash_flow` only looked for keywords in account ids, and the standard chart's ids are numbers (`"2100"`), so every transaction was operating. It now reads the accounts a transaction posts to:
  - Financing: an equity account alongside an asset account (so closing entries to retained earnings are not financing), or a liability whose id or name mentions a loan, borrowing, debt, debentures, a mortgage, an overdraft, notes payable or dividends.
  - Investing: a long-lived asset account together with what it is exchanged for, which is another asset such as cash, or a liability for a purchase on credit. An asset is long-lived when its id or name mentions a fixed asset, equipment, machinery, plant, furniture, a vehicle, a building or property. Accumulated depreciation, amortisation and impairment accounts are not long-lived assets.
  - The description is no longer read. Before, an id mentioning `cash` or `asset` plus "equipment" in the description made a transaction investing, so an "Equipment repair" paid from `cash` was investing. Depreciation, repairs and write-downs are now operating.
  - Operating: everything else. Keywords are case-insensitive, and `_` and `-` read as spaces.
  - Trade payables are now operating, as AS 3 / Ind AS 7 treat them. Before, any account id containing `payable` made a transaction financing, so a purchase on `accounts_payable` moves from financing to operating.
  - Cash flow amounts are unchanged: each item is still its transaction's total debits.
- `Ledger::delete_account` no longer deletes an account that is still in use. Before, it removed an account with posted transactions, which left those transactions pointing at nothing: the trial balance and balance sheet lost that side of every entry, and the cash flow statement could no longer tell what the account was. It also removed a parent and left its children pointing at a missing parent. Delete the account's transactions and its child accounts first; the account is left in place when the delete is refused.

### Breaking changes
- `LedgerError` has two new variants, `AccountHasTransactions(String)` and `AccountHasChildren(String)`, returned by `Ledger::delete_account` for an account that is still in use. An exhaustive `match` on `LedgerError` needs arms for them. Code that deleted a used account through the `Ledger` now gets an error; `AccountStore::delete_account` itself is unchanged.
- `reports::classify_cash_flow` and `reports::cash_flow` take the accounts as a new `&HashMap<String, Account>` argument, keyed by account id. `Ledger::generate_cash_flow` is unchanged and passes every account in the ledger.
- `accounting_core::Error` has a new `Posting(PostingError)` variant, a new `Gstr1(Gstr1Error)` variant, and with the `pdf` feature a `Pdf(PdfError)` variant. An exhaustive `match` on it needs arms for them.
- `InvoiceError` has a new `InvalidParty { role, reason }` variant, returned when an invoice is printed with parties that don't match it. An exhaustive `match` on `InvoiceError` needs an arm for it.
- `GstInvoice::buyer_gstin: Gstin` is replaced by `GstInvoice::buyer: Recipient`. Read the GSTIN with `invoice.buyer.gstin()` (an `Option`) and the state with `invoice.buyer.place_of_supply()`. In JSON, `"buyer_gstin": "29..."` becomes `"buyer": {"registered": "29..."}` or `"buyer": {"unregistered": {"place_of_supply": "07"}}`.
- `InvoiceParty::gstin` is now `Option<Gstin>`. `PartyError` has the new variants `MissingGstin` and `UnexpectedGstin`, and `InvoiceError` has the new variant `InvalidStateCode`. An exhaustive `match` needs arms for them.
- `GstLineItem` has a new public field `treatment`, so code that builds it as a struct literal must set it. `LineItemError` has a new `RateOnUntaxedSupply` variant, and `NilSupplyType` has new `InterB2b` and `IntraB2b` variants; an exhaustive `match` needs arms for them.
- 0% lines on B2B invoices leave `b2b` for Table 8 (`nil`), and an all-untaxed B2B invoice is no longer in `b2b`. `InvoicePrint::title` is "Bill of Supply" for an invoice whose lines are all exempt or non-GST.
- `Gstr1Return` has new `b2cl`, `b2cs` and `nil` fields, and `HsnSummary` has a new `b2c` field. An empty `hsn_b2b` tab is now left out of the JSON.
- `PartyError` has a new `MissingAddress` variant, and `InvoiceParties::check_against` now also returns the error from `GstInvoice::breakdown`, since the Rule 46 check needs the taxable value. An unregistered buyer with an empty name is now accepted below ₹50,000 of taxable value.
- `GstCalculation` and `GstBreakdown` amounts now serialise with 2 decimal places (`"90.00"`, not `"90"`), so a consumer that compares the serialised strings sees different output.
- `GstCalculation::reverse_calculate` rounds a given total with fractions of a paisa to paise, so its `total_amount` is the rounded total.
- `Gstr1Return::build` takes the period's credit notes as a new fourth argument, `&[CreditNote]`, before the HSN/SAC master. Pass `&[]` for none.
- `Gstr1Return` has new `cdnr` and `cdnur` fields. `Gstr1Error` has a new `InvalidCreditNote` variant, `InvoiceError` has new `NoteBeforeOriginal`, `OriginalKindMismatch` and `CreditExceedsInvoice` variants, and `ComplianceIssue` has new `NoteBeforeOriginal`, `OriginalKindMismatch`, `CreditExceedsInvoice` and `CreditNoteTooLate` variants; an exhaustive `match` needs arms for them.
- `GstLineItem` and `GstInvoice` have a new public field `discount`, and `PrintRow` and `InvoicePrint` have new discount and subtotal fields. Code that builds these as struct literals must set them. `GstLineItem::taxable_value` is now net of the line's discount; `gross_value` returns quantity x unit price. `LineItemError`, `InvoiceError` and `ComplianceIssue` each have a new `InvalidDiscount` variant, so an exhaustive `match` needs an arm for it. `accounting_core::Error` has a new `Discount(DiscountError)` variant, so `Discount::check` and `GstDocument::check_discount` work with `?`. Invoices without a discount are priced, reported and printed as before.

- The crate version is now 0.3.0.
- The PDF no longer prints a footer note by default. `DEFAULT_FOOTER_NOTE` ("E-Invoice Ready") is removed, and `PdfOptions::footer_note` is now `Option<String>`, `None` by default, printed as given on every page. Set `footer_note: Some(..)` to print one.
- `InvoicePrint::place_of_supply` is now a state label such as `29 - Karnataka` instead of the bare code `29`, and the PDF prints "Place of Supply: 29 - Karnataka". `InvoicePrint` has a new `buyer_state` field, the buyer's state label, which the PDF prints under the Bill To address. Code that builds `InvoicePrint` as a struct literal must set it.
- `GstLineItem` has a new public field `unit`, so code that builds it as a struct literal must set it. The PDF item table's Qty column is 3 mm wider and the Description column 3 mm narrower.
- `InvoicePrint` has new fields `due_date`, `reference`, `ship_to` and `notes`, so code that builds it as a struct literal must set them.
- `InvoicePrint` has new fields `payment`, `upi_uri` and `total_amount`, so code that builds it as a struct literal must set them.
- `InvoicePrint` JSON must now carry `buyer_state` and `total_amount`, so print models serialised by 0.2 no longer deserialise; rebuild them with `InvoicePrint::from_invoice`.
- GSTR-1's HSN summary reports a line's unit in upper case (`nos` is reported, and grouped, as `NOS`). The PDF wraps a long invoice details line, such as "Place of Supply: 26 - Dadra and Nagar Haveli and Daman and Diu", instead of cutting it short.
- `PdfError` has a new `QrCode { reason }` variant, so an exhaustive `match` on it needs an arm.

## 0.2.0

This release refactors the crate to the coding standards in [CLAUDE.md](CLAUDE.md): a functional core behind an imperative shell, small traits, one home per accounting rule, typed errors, and no panics in library code. Balances, GST amounts and reconciliation scores are unchanged, and every existing test assertion passes with the same expected values. Report totals change only where the old ones were wrong: see the balance sheet fix under Fixes. The public API has breaking changes, listed below.

### Breaking changes

#### Errors
- `LedgerError` moved to `accounting_core::error` (it is still re-exported at the crate root). Its catch-all `Validation(String)` and `InvalidTransaction(String)` variants are replaced by structured variants:
  - `DuplicateAccount`
  - `ParentNotFound`
  - `AccountCycle`
  - `TooFewEntries`
  - `Unbalanced { debits, credits }`
  - `NonPositiveAmount`
  - `DuplicateEntry`
  - `InvalidField { field, error: FieldError }`
  - `InvalidPagination(PaginationError)`
- `LedgerError::Storage` and `ReconciliationError::Storage` now carry a boxed source error. Build them with `LedgerError::storage(err)`.
- `GstError::InvalidRate(String)` is split into `ComponentsMismatch`, `UnequalSplit` and `MixedIgstAndSplit`. The unused `GstError::Calculation` is removed.
- `InvoiceError` changes:
  - `InvalidGstin` becomes `{ value, reason: GstinError }`.
  - `InvalidInvoiceNumber` becomes `{ value, reason: InvoiceNumberError }`.
  - `InvalidLineItem` carries a `LineItemError`.
  - An invoice with no lines now fails with `EmptyInvoice`.
- New crate-level `accounting_core::Error` and `accounting_core::Result`. Every module error converts into them via `From`.

#### Storage and ledger
- `LedgerStorage` is split into `AccountStore` and `TransactionStore`, which do data access only. `LedgerStorage` is now a blanket trait over the two.
  - `get_account_transactions` and `get_transactions` are replaced by `list_transactions(&TransactionFilter, PaginationOption)`.
  - `get_account_balance`, `get_trial_balance` and `get_account_balances_by_type` are removed from storage. The ledger computes them with the pure functions in `ledger::balances`.
- `Ledger<S>` owns a single store and no longer requires `S: Clone`. Use `Ledger::storage()` and `Ledger::into_storage()` to reach it.
- `MemoryStorage` and `MemoryReconciliationStorage` are plain owned maps with no locks.
  - Their `clear` and `add_ledger_transaction` methods take `&mut self`.
  - `reconciled_marks` returns a reference.
- Removed:
  - `AccountManager`, `TransactionManager`, `StandardChartOfAccounts`, and the `ChartOfAccounts` and `ReportGenerator` traits. Use the `Ledger` methods `child_accounts`, `account_path` and `setup_standard_chart_of_accounts`. The chart itself is now the public `STANDARD_CHART` table.
  - `ledger::account::utils::create_standard_chart` and the `accounting_core::core` module re-export.
  - The `ZERO` static. Use `BigDecimal::zero()` and `.is_zero()`.
  - `validate_positive_amount` (`Transaction::validate` already enforces it), and the no-op `validate_account_deletion` and `validate_account_references` validator methods.
- `DefaultAccountValidator` and `DefaultTransactionValidator` moved to `utils::validation`, next to the enhanced validators. Both are still re-exported at the crate root.
- Renamed:

  | Old | New |
  |-----|-----|
  | `Ledger::get_transactions` | `list_transactions` |
  | `Ledger::get_account_transactions` | `list_account_transactions` |
  | `Ledger::get_all_transactions` | `list_all_transactions` |
  | `Ledger::get_all_account_transactions` | `list_all_account_transactions` |
  | `ListResponse::to_paginated_response` | `into_paginated_response` |

- `ListResponse::items` returns `&[T]`.
- `reports::total` takes the section's `AccountType` and nets balances on the opposite side instead of adding them.
- Report DTOs (`BalanceSheet`, `IncomeStatement`, `CashFlowStatement`, `CashFlowItem`, `LedgerIntegrityReport`) moved to `accounting_core::reports`. They are still re-exported at the crate root.

#### GST and invoices
- `GstCalculator::calculate_with_rate` is removed. Use `GstCalculation::calculate`.
- `GstCategory::rate`, `intra_state_rate` and `inter_state_rate` take `self` by value.

#### Reconciliation
- `ReconciliationEngine::reconcile` takes `&[LedgerTransaction]` and `&[ExternalTransaction]` instead of owned vectors.
- `ReconciliationConfig` has a new `weights: ScoringWeights` field. The defaults equal the old hard-coded weights.

#### API surface
- Constructors take `impl Into<String>`. This covers `Account`, `Entry`, `Transaction`, `TransactionBuilder`, `Ledger::create_account`, the transaction patterns, `GstLineItem`, `GstInvoice`, `LedgerTransaction` and `ExternalTransaction`. Calls that passed `"x".into()` must now pass `"x"`.
- `EntryType` is `Copy`.
- The crate root, `tax`, `invoice`, `reconciliation` and `utils` re-export items by name instead of by glob.

### Fixes
- `update_transaction` checks that every account on the new version exists before changing any balance. Previously a missing account was skipped silently, which applied only part of the transaction. Reversals (the old version on update, and `delete_transaction`) still skip accounts that have since been deleted, so such a transaction can always be removed.
- Balance sheet and income statement totals now respect the debit/credit side. A net loss, or any balance on the opposite side of its account's normal balance (e.g. an overdrawn asset), used to be added to its section's total instead of subtracted, so a correct ledger with a loss was reported as unbalanced.
- GSTIN parsing:
  - A state code with a sign or other non-digit (e.g. `+7`) is rejected; it used to parse as a number.
  - The checksum no longer maps unknown characters to zero.
- `PaginatedResponse::new` no longer divides by zero when `page_size` is 0, and `PaginationParams::offset` saturates instead of overflowing.
- `account_path` detects cycles in parent links, and builds the path in linear time.

### Internal
- New modules:
  - `error`
  - `reports`, with pure report builders
  - `ledger::balances`, with pure balance and trial-balance functions
  - `reconciliation::scoring`, with per-dimension scoring
- The reconciliation engine is split into `engine::{state, passes::{reference, exact, scored, suggestions}}` and `reconciliation::report`.
- One home per rule:
  - `AccountType::balance_effect`
  - `EntryType::{opposite, signed}`
  - `PaginationOption::paginate`
  - `TransactionFilter`
  - `GstRate::for_supply`
  - `tax::percent_of`
- Lint policy:
  - `unsafe_code` is forbidden.
  - `unwrap`, `expect` and `panic!` are denied in library code.
  - Library functions are capped at 60 lines by `clippy::too_many_lines`.
  - `missing_docs` warns.
  - Pedantic clippy warnings on the library went from 193 to 0.
- `rustfmt.toml` now matches the crate's 2021 edition. CI runs every example.

### Deferred to follow-up work
These are behaviour changes, so this refactor deliberately left them out:
- Round GST amounts to paise, with an explicit rounding mode and a choice between per-line and per-invoice rounding.
- Move `GstCategory` rates to the GST 2.0 schedule (0/5/18/40, effective 22 Sep 2025), driven by the same versioned data as `HsnMaster`.
- Make `record_transaction`, `update_transaction` and `delete_transaction` atomic. They write the transaction and each account separately, so a storage failure part-way leaves partial state.
- Keep `delete_account` from deleting an account that transactions still reference.
- Honour `start_date` in the income statement (it is currently cumulative to `end_date`), and classify cash flow by account type rather than keywords in account ids.
- Inject a clock instead of calling `Utc::now()` inside domain types.
