use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    dto::{self, AuthEnvelope, Id, OperationResult, PosUser},
    error::{ApiError, Result},
    money::{Money, format_cents},
    operations::{Check, Recorded, run_recorded},
    state::{Gate, Store},
    time::UtcMicros,
};

#[derive(Serialize)]
pub struct Account {
    id: Id,
    name: String,
    phone: Option<String>,
    note: Option<String>,
    credit_limit: Option<Money>,
    balance: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    search: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Details {
    name: String,
    phone: Option<String>,
    note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    id: Id,
    name: String,
    phone: Option<String>,
    note: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    credit_limit: Option<Money>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CorrectionResult {
    id: Id,
    pub duplicate: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Merge {
    source: Id,
    target: Id,
    reason: String,
    client_reference: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    id: Id,
    debt: Id,
    reason: String,
    client_reference: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reverse {
    id: Id,
    reason: String,
    client_reference: String,
}

enum Correction {
    Merge { source: Id, target: Id },
    Move { id: Id, debt: Id },
    Reverse { id: Id },
}

pub(crate) const MERGE: &str = "customer_merge";
pub(crate) const MOVE: &str = "debt_payment_move";
pub(crate) const REVERSE: &str = "debt_payment_reverse";

struct Request {
    change: Correction,
    reason: String,
    reference: String,
}

impl Request {
    fn new(change: Correction, reason: String, reference: String) -> Self {
        Self {
            change,
            reason,
            reference,
        }
    }

    fn canonical(&self, actor: Id) -> Result<String> {
        let reason = self.reason.trim();
        if reason.is_empty() || reason.chars().count() > 120 || reason.contains('\0') {
            return Err(ApiError::validation(
                "reason",
                "Enter a reason of 1 to 120 characters.",
            ));
        }
        let fields = match self.change {
            Correction::Merge { source, target } => json!({"source":source,"target":target}),
            Correction::Move { id, debt } => json!({"id":id,"debt":debt}),
            Correction::Reverse { id } => json!({"id":id}),
        };
        Ok(json!({"actor":actor,"reason":reason,"fields":fields}).to_string())
    }
}

fn merge_request(input: Merge) -> Request {
    Request::new(
        Correction::Merge {
            source: input.source,
            target: input.target,
        },
        input.reason,
        input.client_reference,
    )
}

fn move_request(input: Move) -> Request {
    Request::new(
        Correction::Move {
            id: input.id,
            debt: input.debt,
        },
        input.reason,
        input.client_reference,
    )
}

fn reverse_request(input: Reverse) -> Request {
    Request::new(
        Correction::Reverse { id: input.id },
        input.reason,
        input.client_reference,
    )
}

pub(crate) fn canonical(command: &str, input: &Value, actor: Id) -> Option<String> {
    let request = match command {
        MERGE => merge_request(serde_json::from_value(input.clone()).ok()?),
        MOVE => move_request(serde_json::from_value(input.clone()).ok()?),
        REVERSE => reverse_request(serde_json::from_value(input.clone()).ok()?),
        _ => return None,
    };
    request.canonical(actor).ok()
}

pub fn customer_merge(store: &Store, body: Value) -> Result<CorrectionResult> {
    let request = dto::decode::<AuthEnvelope<Merge>>(body)?.request;
    run_recorded(store, &request.session_id, &merge_request(request.input))
}

pub fn debt_payment_move(store: &Store, body: Value) -> Result<CorrectionResult> {
    let request = dto::decode::<AuthEnvelope<Move>>(body)?.request;
    run_recorded(store, &request.session_id, &move_request(request.input))
}

pub fn debt_payment_reverse(store: &Store, body: Value) -> Result<CorrectionResult> {
    let request = dto::decode::<AuthEnvelope<Reverse>>(body)?.request;
    run_recorded(store, &request.session_id, &reverse_request(request.input))
}

impl Recorded for Request {
    type Output = CorrectionResult;
    type Prepared = ();

    const GATE: Gate = Gate::Admin;

    fn command(&self) -> &'static str {
        match self.change {
            Correction::Merge { .. } => MERGE,
            Correction::Move { .. } => MOVE,
            Correction::Reverse { .. } => REVERSE,
        }
    }

    fn reference(&self) -> &str {
        &self.reference
    }

    fn request_json(&self, actor: &PosUser) -> Result<String> {
        self.canonical(actor.id)
    }

    fn replayed(&self, saved: OperationResult, _actor: &PosUser) -> Result<CorrectionResult> {
        match saved {
            OperationResult::CustomerCorrection(saved) => Ok(saved),
            _ => Err(ApiError::new("storage_error", "Storage is unavailable.")),
        }
    }

    // Only a merge can be refused before anything is written: a payment correction is checked as it
    // is made, by `payment_corrections::apply`.
    fn check(&self, tx: &Transaction<'_>, _actor: &PosUser) -> Result<Check<CorrectionResult, ()>> {
        if let Correction::Merge { source, target } = self.change {
            if source == target {
                return Err(ApiError::validation(
                    "target",
                    "Choose a different customer.",
                ));
            }
            account(tx, source)?;
            account(tx, target)?;
        }
        Ok(Check::Ready(()))
    }

    fn write(
        &self,
        tx: &Transaction<'_>,
        actor: &PosUser,
        (): (),
        now: UtcMicros,
    ) -> Result<CorrectionResult> {
        let reason = self.reason.trim();
        let (id, entity, details) = match self.change {
            Correction::Merge { source, target } => {
                let source_row = account(tx, source)?;
                tx.execute(
                    "UPDATE debts SET customer_id=?1 WHERE customer_id=?2",
                    params![target.value(), source.value()],
                )?;
                tx.execute("DELETE FROM customers WHERE id=?1", [source.value()])?;
                (
                    target,
                    "customer",
                    json!({"source": source, "source_name": source_row.name, "reason": reason}),
                )
            }
            Correction::Move { id, debt } => {
                let source =
                    crate::payment_corrections::apply(tx, id, Some(debt), actor.id, reason, now)?;
                (
                    id,
                    "debt_payment",
                    json!({"source":source,"destination":debt,"reason":reason}),
                )
            }
            Correction::Reverse { id } => {
                let source =
                    crate::payment_corrections::apply(tx, id, None, actor.id, reason, now)?;
                (id, "debt_payment", json!({"debt":source,"reason":reason}))
            }
        };
        audit(tx, actor.id, self.command(), entity, id, now, details)?;
        Ok(CorrectionResult {
            id,
            duplicate: false,
        })
    }
}

pub fn customers_list(store: &Store, body: Value) -> Result<Vec<Account>> {
    let request = dto::decode::<AuthEnvelope<Search>>(body)?.request;
    let (tx, _) = store.authorized_transaction(
        &request.session_id,
        TransactionBehavior::Deferred,
        Gate::Staff,
    )?;
    let accounts = {
        // Every balance comes from one grouped query, not one query for each customer. Only the
        // customers that are shown are added up.
        let mut statement = tx.prepare(&format!(
            "WITH shown AS (
                 SELECT id, name, phone, note, credit_limit_cents FROM customers
                 WHERE ?1 IS NULL OR instr(fold(name), fold(?1))>0
                    OR instr(COALESCE(phone,''), ?1)>0)
             SELECT c.id, c.name, c.phone, c.note, c.credit_limit_cents, COALESCE(owed.total, 0)
             FROM shown c LEFT JOIN (
                 SELECT d.customer_id, SUM(d.remaining_balance_cents) AS total FROM debts d
                 WHERE d.customer_id IN (SELECT id FROM shown) AND {OWED_DEBT}
                 GROUP BY d.customer_id) owed ON owed.customer_id=c.id
             ORDER BY lower(c.name), c.id"
        ))?;
        let mut rows = statement.query([request.input.search.as_deref().map(str::trim)])?;
        let mut accounts = Vec::new();
        while let Some(row) = rows.next()? {
            accounts.push(Account {
                id: Id::new(row.get(0)?)?,
                name: row.get(1)?,
                phone: row.get(2)?,
                note: row.get(3)?,
                credit_limit: row
                    .get::<_, Option<i64>>(4)?
                    .map(Money::from_cents)
                    .transpose()?,
                balance: format_cents(i128::from(row.get::<_, i64>(5)?)),
            });
        }
        accounts
    };
    tx.commit()?;
    Ok(accounts)
}

pub fn customer_create(store: &Store, body: Value) -> Result<Account> {
    let request = dto::decode::<AuthEnvelope<Details>>(body)?.request;
    let (tx, actor) = store.authorized_write(&request.session_id, Gate::Staff)?;
    let (name, phone, note) = fields(
        &request.input.name,
        request.input.phone.as_deref(),
        request.input.note.as_deref(),
    )?;
    let id = tx.query_row(
        "INSERT INTO customers(name,phone,note) VALUES(?1,?2,?3) RETURNING id",
        params![name, phone, note],
        |row| row.get(0),
    )?;
    let id = Id::new(id)?;
    let mut details = json!({"name": name});
    if let Some(phone) = phone {
        details["phone"] = json!(phone);
    }
    audit(
        &tx,
        actor,
        "create",
        "customer",
        id,
        UtcMicros::now(),
        details,
    )?;
    let result = account(&tx, id)?;
    tx.commit()?;
    Ok(result)
}

pub fn customer_update(store: &Store, body: Value) -> Result<Account> {
    let request = dto::decode::<AuthEnvelope<Update>>(body)?.request;
    let (tx, actor) = store.authorized_write(&request.session_id, Gate::Admin)?;
    let input = request.input;
    let (name, phone, note) = fields(&input.name, input.phone.as_deref(), input.note.as_deref())?;
    let before = account(&tx, input.id)?;
    tx.execute(
        "UPDATE customers SET name=?1, phone=?2, note=?3, credit_limit_cents=?4 WHERE id=?5",
        params![
            name,
            phone,
            note,
            input.credit_limit.map(Money::cents),
            input.id.value()
        ],
    )?;
    let after = account(&tx, input.id)?;
    audit(
        &tx,
        actor,
        "customer_update",
        "customer",
        input.id,
        UtcMicros::now(),
        json!({"before":before, "after":after}),
    )?;
    tx.commit()?;
    Ok(after)
}

fn fields<'a>(
    name: &'a str,
    phone: Option<&'a str>,
    note: Option<&'a str>,
) -> Result<(&'a str, Option<&'a str>, Option<&'a str>)> {
    let name = name.trim();
    let phone = phone.map(str::trim).filter(|value| !value.is_empty());
    let note = note.map(str::trim).filter(|value| !value.is_empty());
    if name.is_empty() || name.chars().count() > 255 {
        return Err(ApiError::validation(
            "name",
            "Enter a name of 1 to 255 characters.",
        ));
    }
    if phone.is_some_and(|value| value.chars().count() > 64) {
        return Err(ApiError::validation("phone", "Use at most 64 characters."));
    }
    if note.is_some_and(|value| value.chars().count() > 4000) {
        return Err(ApiError::validation("note", "Use at most 4000 characters."));
    }
    Ok((name, phone, note))
}

fn audit(
    tx: &Transaction<'_>,
    actor: Id,
    action: &str,
    entity: &str,
    id: Id,
    now: UtcMicros,
    details: Value,
) -> Result<()> {
    tx.execute(
        "INSERT INTO audit_log(user_id, action, entity_type, entity_id, occurred_at, details_json)
                VALUES(?1,?2,?3,?4,?5,?6)",
        params![
            actor.value(),
            action,
            entity,
            id.value(),
            now.value(),
            details.to_string()
        ],
    )?;
    Ok(())
}

pub(crate) fn identity(tx: &Transaction<'_>, id: Id) -> Result<(String, Option<String>)> {
    tx.query_row(
        "SELECT name,phone FROM customers WHERE id=?1",
        [id.value()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| ApiError::new("not_found", "Customer was not found."))
}

pub(crate) fn legacy_customer(tx: &Transaction<'_>, name: &str) -> Result<Option<Id>> {
    let mut statement =
        tx.prepare("SELECT id FROM customers WHERE fold(name)=fold(?1) LIMIT 2")?;
    let mut rows = statement.query([name])?;
    let id = rows.next()?.map(|row| row.get(0)).transpose()?;
    if rows.next()?.is_some() {
        return Err(ApiError::validation(
            "customer_id",
            "Select the customer by account.",
        ));
    }
    id.map(Id::new).transpose()
}

pub(crate) fn resolve(
    tx: &Transaction<'_>,
    actor: Id,
    id: Option<Id>,
    name: &str,
) -> Result<Id> {
    let existing = match id {
        Some(id) => Some(id),
        None => legacy_customer(tx, name)?,
    };
    if let Some(id) = existing {
        identity(tx, id)?;
        return Ok(id);
    }
    let id = Id::new(tx.query_row(
        "INSERT INTO customers(name) VALUES(?1) RETURNING id",
        [name],
        |row| row.get(0),
    )?)?;
    audit(
        tx,
        actor,
        "create",
        "customer",
        id,
        UtcMicros::now(),
        json!({"name": name}),
    )?;
    Ok(id)
}

// A debt counts toward what a customer owes while it is open and its sale, if it has one, is not
// cancelled (`d` is the debt). The one customer's balance and the list's grouped one share it.
const OWED_DEBT: &str = "d.status='open'
    AND NOT EXISTS(SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.is_cancelled=1)";

fn balance(tx: &Transaction<'_>, id: Id) -> Result<i128> {
    let mut statement = tx.prepare(&format!(
        "SELECT d.remaining_balance_cents FROM debts d WHERE d.customer_id=?1 AND {OWED_DEBT}"
    ))?;
    let mut rows = statement.query([id.value()])?;
    let mut balance = 0;
    while let Some(row) = rows.next()? {
        balance += i128::from(row.get::<_, i64>(0)?);
    }
    Ok(balance)
}

fn account(tx: &Transaction<'_>, id: Id) -> Result<Account> {
    let (name, phone, note, limit): (_, _, _, Option<i64>) = tx
        .query_row(
            "SELECT name,phone,note,credit_limit_cents FROM customers WHERE id=?1",
            [id.value()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?
        .ok_or_else(|| ApiError::new("not_found", "Customer was not found."))?;
    Ok(Account {
        id,
        name,
        phone,
        note,
        credit_limit: limit.map(Money::from_cents).transpose()?,
        balance: format_cents(balance(tx, id)?),
    })
}

/// Refuses a credit sale that would take the customer past their credit limit.
pub(crate) fn check_credit(tx: &Transaction<'_>, id: Id, additional: Money) -> Result<()> {
    check_limit(
        tx,
        id,
        additional,
        "This sale would exceed the customer credit limit.",
    )
}

/// The same limit for a debt that is not a sale: a manual debt, a debt raised, or a debt moved to
/// this customer. `additional` is only what the change adds to the balance.
pub(crate) fn check_debt_credit(tx: &Transaction<'_>, id: Id, additional: Money) -> Result<()> {
    check_limit(
        tx,
        id,
        additional,
        "This debt would exceed the customer credit limit.",
    )
}

fn check_limit(
    tx: &Transaction<'_>,
    id: Id,
    additional: Money,
    message: &'static str,
) -> Result<()> {
    let limit: Option<i64> = tx
        .query_row(
            "SELECT credit_limit_cents FROM customers WHERE id=?1",
            [id.value()],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| ApiError::new("not_found", "Customer was not found."))?;
    if let Some(limit) = limit {
        let balance = balance(tx, id)?;
        if balance + i128::from(additional.cents()) > i128::from(limit) {
            let limit = format_cents(i128::from(limit));
            let balance = format_cents(balance);
            let mut err = ApiError::new("credit_limit", message);
            err.details = Some(json!({"limit":limit,"balance":balance}));
            return Err(err);
        }
    }
    Ok(())
}
