use crate::{
    documents::Doc,
    error::{ApiError, Result},
    money::Money,
    time::{Preset, UtcMicros},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

pub const MAX_SAFE_ID: i64 = 9_007_199_254_740_991;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Id(i64);
impl Id {
    pub fn new(value: i64) -> Result<Self> {
        if (1..=MAX_SAFE_ID).contains(&value) {
            Ok(Self(value))
        } else {
            Err(ApiError::validation("id", "Invalid identifier."))
        }
    }
    pub fn value(self) -> i64 {
        self.0
    }
}
impl Serialize for Id {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_i64(self.0)
    }
}
impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Self::new(i64::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

// A present optional field must have its declared type; JSON null is not omission.
pub fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request<T> {
    pub session_id: String,
    #[serde(
        deserialize_with = "object",
        bound(deserialize = "T: Deserialize<'de>")
    )]
    pub input: T,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicEnvelope<T> {
    #[serde(
        deserialize_with = "object",
        bound(deserialize = "T: Deserialize<'de>")
    )]
    pub input: T,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthEnvelope<T> {
    #[serde(
        deserialize_with = "object",
        bound(deserialize = "T: Deserialize<'de>")
    )]
    pub request: Request<T>,
}

// Serde structs also accept sequences; command envelopes require JSON objects.
fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> std::result::Result<T, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    if !value.is_object() {
        return Err(serde::de::Error::custom("Expected a JSON object."));
    }
    T::deserialize(value).map_err(serde::de::Error::custom)
}

// Decode at the adapter boundary so serde failures use the public error envelope.
pub fn decode<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T> {
    if !value.is_object() {
        return Err(ApiError::validation("input", "Invalid command input."));
    }
    serde_json::from_value(value)
        .map_err(|_| ApiError::validation("input", "Invalid command input."))
}

/// Rows in one page when the call names no `limit`.
pub const DEFAULT_PAGE_LIMIT: usize = 50;
/// The most rows one page may hold.
pub const MAX_PAGE_LIMIT: usize = 200;

/// The `limit` and `offset` of a paged command, checked. A paged command's input has two
/// optional fields, `limit` and `offset`, kept as raw JSON so a wrong kind of value is refused
/// by name (`limit` or `offset`) and not as "Invalid command input.".
#[derive(Debug, Clone, Copy)]
pub struct Paging {
    pub limit: usize,
    pub offset: u64,
}

impl Paging {
    /// `limit` is a whole number from 1 to 200 (default 50) and `offset` a whole number from 0 up
    /// (default 0). Anything else is a `validation` error on that field.
    pub fn new(limit: Option<&serde_json::Value>, offset: Option<&serde_json::Value>) -> Result<Self> {
        let limit = match limit {
            None => DEFAULT_PAGE_LIMIT,
            Some(value) => value
                .as_u64()
                .and_then(|limit| usize::try_from(limit).ok())
                .filter(|limit| (1..=MAX_PAGE_LIMIT).contains(limit))
                .ok_or_else(|| ApiError::validation("limit", "Use a limit from 1 to 200."))?,
        };
        let offset = match offset {
            None => 0,
            Some(value) => value
                .as_u64()
                .filter(|offset| i64::try_from(*offset).is_ok())
                .ok_or_else(|| ApiError::validation("offset", "Use a whole number from 0 up."))?,
        };
        Ok(Self { limit, offset })
    }

    /// The SQL `LIMIT`: one row more than the page, which tells whether another page follows.
    pub fn fetch_limit(self) -> i64 {
        self.limit as i64 + 1
    }

    /// The SQL `OFFSET`.
    pub fn sql_offset(self) -> i64 {
        self.offset as i64
    }
}

/// What every paged command returns: at most `limit` rows and where the next page starts,
/// or `null` on the last page. The whole list is never counted.
#[derive(Debug, Serialize)]
pub struct Page<T> {
    pub rows: Vec<T>,
    pub next_offset: Option<u64>,
}

impl<T> Page<T> {
    /// `fetched` is what a query with `paging.fetch_limit()` read from `paging.offset`. The one
    /// row beyond the limit is dropped, and its being there is what gives `next_offset`.
    pub fn cut(mut fetched: Vec<T>, paging: Paging) -> Self {
        let more = fetched.len() > paging.limit;
        fetched.truncate(paging.limit);
        let next_offset = more.then(|| paging.offset + fetched.len() as u64);
        Self {
            rows: fetched,
            next_offset,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Cash,
    Card,
    Other,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Admin,
    User,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum SaleStatus {
    Paid,
    Partial,
    Debt,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DebtStatus {
    Open,
    Paid,
    Cancelled,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegisterStatus {
    Open,
    Closed,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MovementKind {
    Sale,
    DebtPayment,
    CashIn,
    CashOut,
}
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CashKind {
    CashIn,
    CashOut,
}
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Ar,
    En,
}
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaymentFilter {
    Cash,
    Card,
    Other,
    All,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryReason {
    MissingDatabase,
    CorruptDatabase,
    NewerSchema,
    MigrationFailed,
    ReplacementInterrupted,
    StorageError,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AppStatus {
    FirstRun {
        schema_version: Option<u32>,
        dataset_epoch: Option<String>,
        reason: RecoveryReason,
    },
    Ready {
        schema_version: u32,
        dataset_epoch: String,
        reason: Option<RecoveryReason>,
    },
    Recovery {
        schema_version: Option<u32>,
        dataset_epoch: Option<String>,
        reason: RecoveryReason,
    },
}

#[derive(Debug, Serialize)]
pub struct PosUser {
    pub id: Id,
    pub username: String,
    pub role: Role,
    pub is_active: bool,
    pub must_change_password: bool,
    pub is_admin: bool,
}
#[derive(Debug, Serialize)]
pub struct AuthSession {
    pub session_id: String,
    pub user: PosUser,
    /// True when the idle lock closed this session. Only `auth_unlock` opens it again.
    pub locked: bool,
}
/// What `setup_create` returns: the ready status, plus the one-time recovery code to write down.
#[derive(Debug, Serialize)]
pub struct SetupCreated {
    #[serde(flatten)]
    pub status: AppStatus,
    pub recovery_code: String,
}
#[derive(Debug, Serialize)]
pub struct RecoveryCodeStatus {
    pub created_at: Option<UtcMicros>,
    pub username: Option<String>,
    /// False when there is no code, or its maker is no longer an active owner (the code would be refused).
    pub works: bool,
}
#[derive(Debug, Serialize)]
pub struct RecoveryCodeCreated {
    pub recovery_code: String,
    pub created_at: UtcMicros,
    pub username: String,
}
#[derive(Debug, Serialize)]
pub struct Recovered {
    pub username: String,
    pub recovery_code: String,
}
#[derive(Debug, Serialize)]
pub struct Variant {
    pub id: Id,
    pub product: Id,
    pub name: String,
    pub price: Money,
    pub is_active: bool,
    pub sort_order: u32,
}
#[derive(Debug, Serialize)]
pub struct Product {
    pub id: Id,
    pub name: String,
    pub category: String,
    pub price: Money,
    pub is_active: bool,
    pub created_at: UtcMicros,
    pub updated_at: UtcMicros,
    pub variants: Vec<Variant>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaleItem {
    pub id: Id,
    pub sale: Id,
    pub product: Id,
    pub product_name: String,
    pub variant: Option<Id>,
    pub variant_name: String,
    pub unit_price: Money,
    pub quantity: u32,
    pub line_total: Money,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct SalePayment {
    pub id: Id,
    pub sale: Id,
    pub amount: Money,
    pub method: Method,
    pub occurred_at: UtcMicros,
    pub recorded_by: Option<Id>,
    pub cash_attached: Option<bool>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Sale {
    pub id: Id,
    pub order_number: u64,
    pub occurred_at: UtcMicros,
    pub total: Money,
    pub status: SaleStatus,
    pub method: Method,
    pub amount_paid: Money,
    pub cash_received: Option<Money>,
    pub change: Option<Money>,
    pub remaining: Money,
    pub created_by: Option<Id>,
    pub created_by_username: Option<String>,
    pub is_cancelled: bool,
    /// True when the sale left an amount owing at checkout (a debt row is linked to it). It stays
    /// true after the debt is paid off: `method` is what was chosen at checkout, not how it was paid.
    /// Saved checkout results from before this field have none and read as false.
    #[serde(default)]
    pub on_credit: bool,
    pub client_reference: Option<String>,
    pub notes: String,
    pub items: Vec<SaleItem>,
    pub payments: Vec<SalePayment>,
    #[serde(default)]
    pub returns: Vec<SaleReturn>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct SaleCreated {
    pub sale: Sale,
    pub cash_attached: Option<bool>,
    pub duplicate: bool,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct SaleCancelled {
    pub sale: Sale,
    pub return_entry: Option<SaleReturn>,
    pub duplicate: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaleReturn {
    pub id: Id,
    pub is_cancel: bool,
    pub total: Money,
    pub debt_reduced: Money,
    pub refund_cash: Money,
    pub refund_card: Money,
    pub refund_other: Money,
    pub drawer_cash: Money,
    pub reason: String,
    pub actor: Id,
    pub occurred_at: UtcMicros,
    pub client_reference: String,
    pub lines: Vec<ReturnedLine>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReturnedLine {
    pub item_id: Id,
    pub quantity: u32,
    pub value: Money,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DebtPayment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reversed_at: Option<UtcMicros>,
    pub id: Id,
    pub debt: Id,
    pub amount: Money,
    pub method: Method,
    pub occurred_at: UtcMicros,
    pub recorded_by: Option<Id>,
    pub cash_attached: Option<bool>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Debt {
    pub id: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub customer_id: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub customer_phone: Option<String>,
    pub customer_name: String,
    pub sale: Option<Id>,
    pub original_amount: Money,
    pub remaining_balance: Money,
    pub status: DebtStatus,
    pub notes: String,
    pub created_by: Option<Id>,
    pub created_at: UtcMicros,
    pub updated_at: UtcMicros,
    pub payments: Vec<DebtPayment>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct DebtCreated {
    pub debt: Debt,
    pub duplicate: bool,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct DebtPaymentCreated {
    pub payment: DebtPayment,
    pub debt: Debt,
    pub sale: Option<Sale>,
    pub duplicate: bool,
}
/// One debt a customer's payment went to: the saved payment and what the debt had left after it.
/// `sale` and `order_number` are empty for a manual debt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomerPaymentLine {
    pub id: Id,
    pub debt: Id,
    pub sale: Option<Id>,
    pub order_number: Option<u64>,
    pub amount: Money,
    pub remaining: Money,
}
/// What `customer_payment_create` saved and what its receipt prints: the payments it made, oldest
/// debt first, the customer as named when it was made, and their balance before and after (money
/// text, as the ledger's totals are: a customer can owe more than one debt may hold).
/// `cash_attached` is empty unless the payment was cash; then it says whether every part of it
/// went into the drawer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomerPaymentCreated {
    pub customer_id: Id,
    pub customer_name: String,
    pub customer_phone: Option<String>,
    pub amount: Money,
    pub method: Method,
    pub balance_before: String,
    pub balance_after: String,
    pub occurred_at: UtcMicros,
    pub recorded_by: Id,
    pub cash_attached: Option<bool>,
    pub payments: Vec<CustomerPaymentLine>,
    pub duplicate: bool,
}
#[derive(Debug, Serialize)]
pub struct Outstanding {
    pub customer_id: Id,
    pub customer_phone: Option<String>,
    pub customer_name: String,
    pub total_outstanding: String,
    pub count: u64,
}
/// One item of a sale the customer still owes or once owed, as their account shows it.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerItem {
    pub id: Id,
    pub product_name: String,
    pub variant_name: String,
    pub unit_price: Money,
    pub quantity: u32,
    /// How many of `quantity` came back. All of them on a cancelled sale.
    pub returned_quantity: u32,
    /// Before returns.
    pub line_total: Money,
}
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LedgerEntry {
    Debt {
        id: Id,
        amount: Money,
        remaining_balance: Money,
        status: DebtStatus,
        occurred_at: UtcMicros,
        sale_id: Option<Id>,
        order_number: Option<u64>,
        notes: String,
        /// The items of the sale this debt came from, in item order. Empty for a debt with no
        /// sale. `project_customer_ledger` leaves it empty and `attach_sale_items` fills it.
        items: Vec<LedgerItem>,
    },
    Payment {
        id: Id,
        amount: Money,
        method: Method,
        occurred_at: UtcMicros,
        debt_id: Id,
        recorded_by: Option<Id>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reversed_at: Option<UtcMicros>,
    },
    /// A return (or a whole-sale cancellation) that lowered this customer's debt: one entry for
    /// each `sale_returns` row with `debt_reduced_cents` above zero. `amount` is the debt reduced.
    Return {
        id: Id,
        amount: Money,
        occurred_at: UtcMicros,
        /// The customer's debt on `sale_id`, the one the return lowered.
        debt_id: Id,
        sale_id: Id,
        order_number: u64,
        is_cancel: bool,
    },
}
/// `total_debts - total_paid - total_returned = total_remaining` for every debt this app made.
/// (An imported old-shop debt whose balance disagrees with its payments breaks it; the import
/// reports those.) A debt on a cancelled sale is listed but not counted, and neither are its
/// payments and returns.
#[derive(Debug, Serialize)]
pub struct CustomerLedger {
    pub customer_id: Option<Id>,
    pub customer_phone: Option<String>,
    pub customer_name: String,
    pub entries: Vec<LedgerEntry>,
    pub total_debts: String,
    pub total_paid: String,
    pub total_returned: String,
    pub total_remaining: String,
    pub debt_count: u64,
    pub payment_count: u64,
    pub return_count: u64,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentKind {
    Sale,
    Debt,
}
#[derive(Debug, Serialize)]
pub struct UnifiedPayment {
    pub id: String,
    pub kind: PaymentKind,
    pub amount: Money,
    pub method: Method,
    pub occurred_at: UtcMicros,
    pub sale_id: Option<Id>,
    pub debt_id: Option<Id>,
    pub customer_name: String,
    pub order_number: Option<u64>,
    pub recorded_by: Option<Id>,
    /// The sale or hand-written debt is cancelled, or this payment has been reversed.
    pub cancelled: bool,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct RegisterSession {
    pub id: Id,
    pub status: RegisterStatus,
    pub opened_at: UtcMicros,
    pub closed_at: Option<UtcMicros>,
    pub opening_float: Money,
    #[serde(default)]
    pub opening_difference: Option<String>,
    pub closing_count: Option<Money>,
    pub expected_total: Option<String>,
    pub difference: Option<String>,
    pub opened_by: Option<Id>,
    /// The opener's user name, so cashiers (who cannot list users) can still see who it was.
    pub opened_by_username: Option<String>,
    pub closed_by: Option<Id>,
    pub closed_by_username: Option<String>,
    pub opening_note: String,
    pub closing_note: String,
}
#[derive(Debug, Serialize)]
pub struct RegisterSummary {
    pub opening: String,
    pub sales_cash_total: String,
    pub sales_cash_count: u64,
    pub debt_cash_total: String,
    pub debt_cash_count: u64,
    pub cash_in_total: String,
    pub cash_out_total: String,
    pub expected: String,
    pub counted: Option<String>,
    pub difference: Option<String>,
}
/// `sale` is the sale's row, for anything that opens it. `order_number` is its receipt number, the
/// one the owner sees on receipts and in History: the two differ after a restore. Both are empty
/// for a movement with no sale.
#[derive(Debug, Serialize, Deserialize)]
pub struct RegisterMovement {
    pub id: Id,
    pub session: Id,
    pub kind: MovementKind,
    pub amount: Money,
    pub reason: String,
    pub sale: Option<Id>,
    pub order_number: Option<u64>,
    pub sale_payment: Option<Id>,
    pub debt_payment: Option<Id>,
    pub method: String,
    pub created_by: Option<Id>,
    pub occurred_at: UtcMicros,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterCurrentInput {
    #[serde(default)]
    pub blind: bool,
}
#[derive(Debug, Serialize)]
pub struct RegisterCurrent {
    pub session: Option<RegisterSession>,
    pub summary: Option<RegisterSummary>,
    pub last_counted_total: Option<Money>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct RegisterOpened {
    pub session: RegisterSession,
    pub duplicate: bool,
}
#[derive(Debug, Serialize)]
pub struct RegisterClosed {
    pub session: RegisterSession,
    pub summary: RegisterSummary,
    pub duplicate: bool,
}
#[derive(Debug, Serialize)]
pub struct RegisterCountFixed {
    pub session: RegisterSession,
    pub duplicate: bool,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct CashMovementCreated {
    pub movement: RegisterMovement,
    pub duplicate: bool,
}
/// What the sales of the period came to, those not made and cancelled inside it (a sale cancelled
/// later still counts). `total_items_sold` is net: the units sold less the units returned or
/// cancelled (so it is below zero when the period only holds returns of earlier sales, as
/// `net_sales` can be). `total_remaining` is what those sales still leave owing, less what their
/// returns took off the debt (a cancel is not taken off).
#[derive(Debug, Serialize)]
pub struct SalesSummary {
    pub total_sales: String,
    pub order_count: u64,
    pub average_order: String,
    pub total_items_sold: i64,
    pub total_paid: String,
    pub total_remaining: String,
}
/// The sales made and cancelled inside the period, counted apart: they are not in any other total.
#[derive(Debug, Serialize)]
pub struct CancelledTotals {
    pub count: u64,
    pub total: String,
}
#[derive(Debug, Serialize)]
pub struct ReturnTotals {
    pub count: u64,
    pub total: String,
    pub debt_reduced: String,
    pub cash: String,
    pub card: String,
    pub other: String,
}

#[derive(Debug, Serialize)]
pub struct BestSeller {
    pub product_id: Id,
    pub product_name: String,
    pub variant_id: Option<Id>,
    pub variant_name: String,
    pub quantity_sold: i64,
    pub revenue: String,
}
// Money collected from debts in the period. `sale_payments` is collected on debts that
// came from a sale; `debt_payments` on manual debts. What a sale paid at checkout is not here.
// A payment made and reversed inside the period is not here. One made before the period and
// reversed in it is taken off, so these can be below zero.
#[derive(Debug, Serialize)]
pub struct Collections {
    pub debt_payments: String,
    pub sale_payments: String,
    pub total: String,
}
// What the counted sales of the period took at checkout. cash + card + other + pay_later
// is the total of those sales. Debt collections are never in here.
#[derive(Debug, Serialize)]
pub struct CheckoutSplit {
    pub cash: String,
    pub card: String,
    pub other: String,
    pub pay_later: String,
}
#[derive(Debug, Serialize)]
pub struct ManualDebts {
    pub count: u64,
    pub total: String,
}
#[derive(Debug, Serialize)]
pub struct SalesReport {
    pub period_label: String,
    pub from_date: String,
    pub to_date: String,
    pub summary: SalesSummary,
    pub cancelled: CancelledTotals,
    pub returns: ReturnTotals,
    pub net_sales: String,
    pub best_sellers: Vec<BestSeller>,
    pub split: CheckoutSplit,
    pub by_status: BTreeMap<SaleStatus, String>,
    pub collections: Collections,
    pub manual_debts: ManualDebts,
    /// The person the report is limited to, or null.
    pub cashier: Option<ReportPerson>,
    /// The drawer session the report covers, or null for a period.
    pub shift: Option<ReportShift>,
    /// One row per person with activity in the report's bounds.
    pub by_cashier: Vec<CashierTotals>,
    /// Every user, for the cashier filter.
    pub cashiers: Vec<ReportPerson>,
}
#[derive(Debug, Clone, Serialize)]
pub struct ReportPerson {
    pub id: Id,
    pub username: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct ReportShift {
    pub id: Id,
    pub opened_at: UtcMicros,
    pub closed_at: Option<UtcMicros>,
    pub opened_by_username: Option<String>,
}
/// What one person did in the report's bounds. Cash and card taken are checkout payments plus
/// debt collections, less the payments they reversed (so they can be below zero); refunds are the
/// returns and cancels they made.
#[derive(Debug, Serialize)]
pub struct CashierTotals {
    pub user_id: Option<Id>,
    pub username: Option<String>,
    pub order_count: u64,
    pub total_sales: String,
    pub return_count: u64,
    pub returns_total: String,
    pub cash_taken: String,
    pub card_taken: String,
    pub cash_refunded: String,
    pub card_refunded: String,
}
#[derive(Debug, Serialize)]
pub struct Setting {
    pub key: String,
    pub value: String,
    pub updated_at: UtcMicros,
}
#[derive(Debug, Serialize)]
pub struct AuditEntry {
    pub id: Id,
    pub user: Option<Id>,
    pub username: Option<String>,
    pub action: String,
    pub entity_type: String,
    pub entity_id: Option<u64>,
    pub entity_label: Option<String>,
    pub occurred_at: UtcMicros,
    // JSON text preserves number tokens through the webview's transport decoder.
    pub details: String,
}
/// One printer the PC knows about, as `printers_list` replies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PrinterInfo {
    pub name: String,
    pub is_default: bool,
}
/// The reply of `print_document`: the paper was sent to the printer.
#[derive(Debug, Serialize)]
pub struct Printed {
    pub printed: bool,
}
#[derive(Debug, Serialize)]
pub struct DocumentImage {
    pub width: u32,
    pub height: u32,
    pub bits: String,
    pub doc: Doc,
}
#[derive(Debug, Serialize)]
pub struct DeleteResult {
    pub id: Id,
    pub deleted: bool,
    pub deactivated: bool,
}
#[derive(Debug, Serialize)]
pub struct PasswordReset {
    pub user: PosUser,
    pub reauthenticate: bool,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateKind {
    LegacyImport,
    BackupRestore,
}
#[derive(Debug, Serialize)]
pub struct Anomaly {
    pub code: String,
    pub entity: String,
    pub id: Option<Id>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StaffAccessChange {
    Removed,
    Reactivated,
    Deactivated,
    RoleChanged,
    PasswordChanged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StaffChange {
    pub username: String,
    pub changes: Vec<StaffAccessChange>,
}

#[derive(Debug, Serialize)]
pub struct Candidate {
    pub candidate_id: String,
    pub kind: CandidateKind,
    pub source_filename: String,
    pub schema_version: u32,
    pub backup_created_at: Option<UtcMicros>,
    /// The shop's name stored in the backup. A legacy import has none yet (null).
    pub shop_name: Option<String>,
    /// The shop's time zone stored in the backup, as an IANA name ("Asia/Riyadh"), or the default
    /// zone when the backup never picked one. The restore note shows the backup's time on that
    /// clock. A legacy import has none (null).
    pub time_zone: Option<String>,
    pub counts: BTreeMap<String, u64>,
    pub anomalies: Vec<Anomaly>,
    pub report_path: String,
    pub requires_owner_login: bool,
    pub staff_changes: Option<Vec<StaffChange>>,
}
#[derive(Debug, Clone, Serialize)]
pub struct BackupResult {
    pub path: String,
    pub sha256: String,
    pub schema_version: u32,
    pub created_at: UtcMicros,
}
#[derive(Debug, Serialize)]
pub struct BackupStatus {
    pub last_copy_at: Option<UtcMicros>,
    pub second_folder: bool,
    pub second_copy_at: Option<UtcMicros>,
}
#[derive(Debug, Serialize)]
pub struct DailyCopy {
    pub name: String,
    pub created_at: UtcMicros,
}
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum OperationResult {
    Sale(SaleCreated),
    Return(Box<SaleCancelled>),
    Debt(DebtCreated),
    Payment(DebtPaymentCreated),
    CustomerPayment(CustomerPaymentCreated),
    Register(RegisterOpened),
    Cash(CashMovementCreated),
    CustomerCorrection(crate::customers::CorrectionResult),
}
#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum OperationLookup {
    Absent,
    /// The reference was saved for another person, command or request.
    Mismatch,
    Committed {
        command: String,
        result: OperationResult,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaleReturnInput {
    pub id: Id,
    pub lines: Vec<ReturnQuantity>,
    pub reason: String,
    pub client_reference: String,
    #[serde(default, deserialize_with = "present")]
    pub refund_cash: Option<Money>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaleCancelInput {
    pub id: Id,
    pub reason: String,
    pub client_reference: String,
    #[serde(default, deserialize_with = "present")]
    pub refund_cash: Option<Money>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReturnQuantity {
    pub item_id: Id,
    pub quantity: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    pub username: String,
    pub password: String,
}
/// The signed-in person's own password, for unlocking or making a new recovery code.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnPassword {
    pub password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recover {
    pub recovery_code: String,
    pub new_password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangePassword {
    pub current: String,
    pub new_password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResetPassword {
    pub user_id: Id,
    pub new_password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateUser {
    pub username: String,
    pub password: String,
    pub role: Role,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateUser {
    pub id: Id,
    #[serde(default, deserialize_with = "present")]
    pub role: Option<Role>,
    #[serde(default, deserialize_with = "present")]
    pub is_active: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductFilter {
    #[serde(default, deserialize_with = "present")]
    pub search: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub category: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub is_active: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub ordering: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariantFilter {
    #[serde(default, deserialize_with = "present")]
    pub product: Option<Id>,
    #[serde(default, deserialize_with = "present")]
    pub is_active: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductSave {
    #[serde(deserialize_with = "required_nullable_id")]
    pub id: Option<Id>,
    pub name: String,
    pub category: String,
    pub is_active: bool,
    #[serde(deserialize_with = "variant_save_objects")]
    pub variants: Vec<VariantSave>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariantSave {
    #[serde(deserialize_with = "required_nullable_id")]
    pub id: Option<Id>,
    pub name: String,
    pub price: Money,
    pub is_active: bool,
}

fn required_nullable_id<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Id>, D::Error> {
    Option::<Id>::deserialize(d)
}

fn variant_save_objects<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<VariantSave>, D::Error> {
    #[derive(Deserialize)]
    struct Entry(#[serde(deserialize_with = "object")] VariantSave);
    Vec::<Entry>::deserialize(d).map(|entries| entries.into_iter().map(|entry| entry.0).collect())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetActive {
    pub id: Id,
    pub is_active: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteInput {
    pub id: Id,
    #[serde(default)]
    pub force: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsSave {
    pub values: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditFilter {
    #[serde(default, deserialize_with = "present")]
    pub action: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub entity_type: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub user: Option<Id>,
    #[serde(default, deserialize_with = "present")]
    pub search: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub limit: Option<serde_json::Value>,
    #[serde(default, deserialize_with = "present")]
    pub offset: Option<serde_json::Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ById {
    pub id: Id,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaleLine {
    pub variant: Id,
    pub quantity: u32,
    pub expected_unit_price: Money,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaleCreate {
    #[serde(default)]
    pub customer_id: Option<Id>,
    pub client_reference: String,
    #[serde(deserialize_with = "sale_line_objects")]
    pub lines: Vec<SaleLine>,
    pub method: Method,
    pub amount_paid: Money,
    #[serde(default, deserialize_with = "present")]
    pub cash_received: Option<Money>,
    #[serde(default)]
    pub customer_name: String,
    #[serde(default)]
    pub notes: String,
}

fn sale_line_objects<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<SaleLine>, D::Error> {
    #[derive(Deserialize)]
    struct Entry(#[serde(deserialize_with = "object")] SaleLine);
    Vec::<Entry>::deserialize(d).map(|entries| entries.into_iter().map(|entry| entry.0).collect())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebtCreate {
    #[serde(default)]
    pub customer_id: Option<Id>,
    pub client_reference: String,
    #[serde(default)]
    pub customer_name: String,
    pub original_amount: Money,
    #[serde(default)]
    pub notes: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebtUpdate {
    pub id: Id,
    #[serde(default, deserialize_with = "present")]
    pub customer_id: Option<Id>,
    #[serde(default, deserialize_with = "present")]
    pub customer_name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub original_amount: Option<Money>,
    #[serde(default, deserialize_with = "present")]
    pub notes: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebtFilter {
    #[serde(default, deserialize_with = "present")]
    pub search: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub status: Option<DebtStatus>,
    #[serde(default, deserialize_with = "present")]
    pub ordering: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub limit: Option<serde_json::Value>,
    #[serde(default, deserialize_with = "present")]
    pub offset: Option<serde_json::Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebtPaymentCreate {
    pub client_reference: String,
    pub debt: Id,
    pub amount: Money,
    pub method: Method,
}
/// One payment from a customer, to be spread over their open debts, oldest first.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerPaymentCreate {
    pub client_reference: String,
    pub customer_id: Id,
    pub amount: Money,
    pub method: Method,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Customer {
    #[serde(default)]
    pub customer_id: Option<Id>,
    #[serde(default)]
    pub customer: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovementFilter {
    #[serde(default, deserialize_with = "present")]
    pub session: Option<Id>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterOpen {
    pub client_reference: String,
    pub opening_float: Money,
    #[serde(default)]
    pub note: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterClose {
    pub id: Id,
    pub counted_total: Money,
    #[serde(default)]
    pub note: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterCountFix {
    pub id: Id,
    pub counted_total: Money,
    pub reason: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CashMovementCreate {
    pub client_reference: String,
    pub session: Id,
    pub kind: CashKind,
    pub amount: Money,
    pub reason: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub client_reference: String,
    /// The pending write being asked about: only that exact request counts as saved.
    pub command: String,
    pub request: serde_json::Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupCreate {
    pub username: String,
    pub password: String,
    pub shop_name: String,
    pub language: Language,
    pub currency: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportPrepare {
    #[serde(default, deserialize_with = "present")]
    pub language: Option<Language>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportApply {
    pub candidate_id: String,
    pub username: String,
    pub password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupLocationSet {
    #[serde(default)]
    pub clear: bool,
}

/// The window's list of requests whose outcome is not known yet, as opaque JSON text.
/// `None` (or an empty list on the window side) clears it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingOperationsSave {
    pub value: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DailyCopiesList {
    #[serde(default, deserialize_with = "present")]
    pub session_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestorePrepare {
    #[serde(default, deserialize_with = "present")]
    pub session_id: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub daily_copy: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub language: Option<Language>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreApply {
    pub candidate_id: String,
    #[serde(default)]
    pub confirm_staff_changes: bool,
    #[serde(default, deserialize_with = "present")]
    pub session_id: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub username: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub password: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateDiscard {
    pub candidate_id: String,
    #[serde(default, deserialize_with = "present")]
    pub session_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaleFilter {
    #[serde(default, deserialize_with = "present")]
    pub preset: Option<Preset>,
    #[serde(default, deserialize_with = "present")]
    pub from_date: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub to_date: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub search: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub ordering: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub status: Option<SaleStatus>,
    #[serde(default, deserialize_with = "present")]
    pub method: Option<Method>,
    #[serde(default, deserialize_with = "present")]
    pub is_cancelled: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub on_credit: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub limit: Option<serde_json::Value>,
    #[serde(default, deserialize_with = "present")]
    pub offset: Option<serde_json::Value>,
}
/// One page of sales. `summary` is on the first page only (`offset` 0), and only for the owner:
/// it is null on every page for a cashier, whose blind count it would give away. It covers every
/// sale the filters find, not just the page. It counts as the sales report does for the same dates
/// (`period_rule`): a sale made and cancelled inside the period, old or new, is not an order and
/// adds no sales; it is counted in `cancelled` instead. A sale cancelled after the period still
/// counts as a sale of it. `returned_total` is every return and every cancel made inside the
/// period, on a sale the filters (but not the dates) find, whenever that sale was made, except on
/// a sale that was made and cancelled inside the period. A search by a name matches the person who
/// did the return. `net_sales` is `total_sales - returned_total`, and is below zero when more was
/// taken back than was sold.
#[derive(Debug, Serialize)]
pub struct SalesPage {
    #[serde(flatten)]
    pub page: Page<Sale>,
    pub summary: Option<SalesListSummary>,
}
#[derive(Debug, Serialize)]
pub struct SalesListSummary {
    pub order_count: u64,
    pub total_sales: String,
    pub returned_total: String,
    pub net_sales: String,
    pub cancelled: CancelledTotals,
}
/// Which document a preview or a print builds.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocumentKind {
    Receipt,
    #[serde(rename = "return_receipt")]
    ReturnReceipt,
    Closeout,
    Statement,
    Report,
    Test,
    #[serde(rename = "payment_receipt")]
    PaymentReceipt,
}
/// What a document needs: a receipt takes a sale `id`, a close-out a drawer `id`, a statement
/// the `customer`, a payment receipt the `client_reference` of the payment or the `id` of a payment
/// in the customer's ledger (not both), and a report
/// a period (`preset` or the two dates) or a `shift_id`, and optionally a `cashier_id`. Times are
/// always in the shop's own time zone.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentRequest {
    #[serde(default)]
    pub customer_id: Option<Id>,
    pub kind: DocumentKind,
    #[serde(default, deserialize_with = "present")]
    pub id: Option<Id>,
    #[serde(default, deserialize_with = "present")]
    pub client_reference: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub customer: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub preset: Option<Preset>,
    #[serde(default, deserialize_with = "present")]
    pub from_date: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub to_date: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub cashier_id: Option<Id>,
    #[serde(default, deserialize_with = "present")]
    pub shift_id: Option<Id>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentsFilter {
    #[serde(default, deserialize_with = "present")]
    pub preset: Option<Preset>,
    #[serde(default, deserialize_with = "present")]
    pub from_date: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub to_date: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub method: Option<PaymentFilter>,
    #[serde(default, deserialize_with = "present")]
    pub limit: Option<serde_json::Value>,
    #[serde(default, deserialize_with = "present")]
    pub offset: Option<serde_json::Value>,
}

/// A report's scope: a period or one drawer session (`shift_id`), optionally for one person.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportInput {
    #[serde(default, deserialize_with = "present")]
    pub preset: Option<Preset>,
    #[serde(default, deserialize_with = "present")]
    pub from_date: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub to_date: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub cashier_id: Option<Id>,
    #[serde(default, deserialize_with = "present")]
    pub shift_id: Option<Id>,
}
