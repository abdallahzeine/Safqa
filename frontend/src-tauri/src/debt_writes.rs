//! Debt mutations under Store exclusion.
#![cfg(windows)]

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;
use serde_json::{Map, json};

use crate::{
    debts::project_debt,
    dto::{
        ById, Debt, DebtCreate, DebtCreated, DebtStatus, DebtUpdate, DeleteResult, Id,
        OperationResult, PosUser,
    },
    error::{ApiError, Result},
    money::Money,
    operations::{self, DEBT_CREATE},
    register::{RegisterBackupWarning, daily_backup_warning, open_shift_id, validate_reference},
    state::{Gate, Store},
    time::UtcMicros,
};

#[derive(Serialize)]
struct ManualDebtRequest<'a> {
    actor_id: Id,
    customer_name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    customer_id: Option<Id>,
    original_amount: Money,
    notes: &'a str,
}

impl<'a> ManualDebtRequest<'a> {
    fn normalize(input: &'a DebtCreate, actor_id: Id) -> Result<Self> {
        validate_reference(&input.client_reference)?;
        let customer_name = if input.customer_id.is_some() {
            ""
        } else {
            validate_customer_name(&input.customer_name)?
        };
        let notes = validate_notes(&input.notes)?;
        let original_amount = validate_original_amount(input.original_amount)?;
        Ok(Self {
            actor_id,
            customer_name,
            customer_id: input.customer_id,
            original_amount,
            notes,
        })
    }

    fn canonical_json(&self) -> Result<String> {
        serde_json::to_string(self).map_err(|_| ApiError::internal())
    }
}

/// The request text `operations` compares when a reference is seen again.
pub(crate) fn canonical_request(input: &DebtCreate, actor: Id) -> Result<String> {
    ManualDebtRequest::normalize(input, actor)?.canonical_json()
}

pub fn debt_create(
    store: &Store,
    session_id: &str,
    input: &DebtCreate,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<DebtCreated> {
    *backup_warning = None;
    let (preflight, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Admin,
    )?;
    let reference = input.client_reference.as_str();
    let mut request = ManualDebtRequest::normalize(input, actor.id)?;
    let ManualDebtRequest {
        customer_name,
        customer_id,
        original_amount,
        notes,
        ..
    } = request;
    let (_, replay) = check_retry(&preflight, &actor, reference, &request)?;
    if let Some(replay) = replay {
        preflight.commit()?;
        return Ok(replay);
    }
    if let Some(id) = customer_id {
        crate::customers::identity(&preflight, id)?;
        crate::customers::check_debt_credit(&preflight, id, original_amount)?;
    }
    preflight.commit()?;

    *backup_warning = daily_backup_warning(store)?;
    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Immediate,
        Gate::Admin,
    )?;
    request.actor_id = actor.id;
    let (canonical, replay) = check_retry(&transaction, &actor, reference, &request)?;
    if let Some(replay) = replay {
        transaction.commit()?;
        return Ok(replay);
    }

    let customer_id =
        crate::customers::resolve(&transaction, actor.id, customer_id, customer_name)?;
    let (customer_name, _) = crate::customers::identity(&transaction, customer_id)?;
    crate::customers::check_debt_credit(&transaction, customer_id, original_amount)?;
    let now = UtcMicros::now();
    // A debt added by hand belongs to the shift open now, if any: it needs no open drawer.
    let shift = open_shift_id(&transaction)?.map(Id::value);
    let id: i64 = transaction.query_row(
        "INSERT INTO debts (customer_name, customer_id, sale_id, original_amount_cents,
            remaining_balance_cents, status, notes, created_by, created_at, updated_at,
            hand_added_shift_id)
         VALUES (?1, ?6, NULL, ?2, ?2, 'open', ?3, ?4, ?5, ?5, ?7) RETURNING id",
        params![
            customer_name,
            original_amount.cents(),
            notes,
            actor.id.value(),
            now.value(),
            customer_id.value(),
            shift
        ],
        |row| row.get(0),
    )?;
    let details =
        json!({"customer_name": customer_name, "amount": original_amount, "manual": true});
    if transaction.execute(
        "INSERT INTO audit_log (user_id, action, entity_type, entity_id, occurred_at, details_json)
         VALUES (?1, 'create', 'debt', ?2, ?3, ?4)",
        params![actor.id.value(), id, now.value(), details.to_string()],
    )? != 1
    {
        return Err(storage_error());
    }
    let debt = project_debt(&transaction, Id::new(id).map_err(|_| storage_error())?)?
        .ok_or_else(storage_error)?;
    let result = DebtCreated {
        debt,
        duplicate: false,
    };
    operations::save(
        &transaction,
        DEBT_CREATE,
        reference,
        actor.id,
        &canonical,
        &result,
        now,
    )?;
    transaction.commit()?;
    Ok(result)
}

pub fn debt_update(
    store: &Store,
    session_id: &str,
    input: &DebtUpdate,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<Debt> {
    *backup_warning = None;
    let (preflight, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Admin)?;
    let current = read_editable_debt(&preflight, input.id)?;
    let edit = DebtEdit::against(input, &current)?;
    edit.validate_customer(&preflight)?;
    preflight.commit()?;
    if edit.is_empty() {
        return Ok(current);
    }

    *backup_warning = daily_backup_warning(store)?;
    let (transaction, actor_id) =
        store.authorized_transaction(session_id, TransactionBehavior::Immediate, Gate::Admin)?;
    let current = read_editable_debt(&transaction, input.id)?;
    let edit = DebtEdit::against(input, &current)?;
    let result = if edit.is_empty() {
        current
    } else {
        edit.apply(&transaction, &current, actor_id)?;
        project_debt(&transaction, input.id)?.ok_or_else(storage_error)?
    };
    transaction.commit()?;
    Ok(result)
}

pub fn debt_delete(
    store: &Store,
    session_id: &str,
    input: &ById,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<DeleteResult> {
    *backup_warning = None;
    let (preflight, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Admin)?;
    read_deletable_debt(&preflight, input.id)?;
    preflight.commit()?;

    *backup_warning = daily_backup_warning(store)?;
    let (transaction, actor_id) =
        store.authorized_transaction(session_id, TransactionBehavior::Immediate, Gate::Admin)?;
    let (customer_name, amount) = read_deletable_debt(&transaction, input.id)?;
    if transaction.execute("DELETE FROM debts WHERE id = ?1", [input.id.value()])? != 1 {
        return Err(storage_error());
    }
    let now = UtcMicros::now();
    let details = json!({"customer_name": customer_name, "amount": amount});
    if transaction.execute(
        "INSERT INTO audit_log (user_id, action, entity_type, entity_id, occurred_at, details_json)
         VALUES (?1, 'delete', 'debt', ?2, ?3, ?4)",
        params![
            actor_id.value(),
            input.id.value(),
            now.value(),
            details.to_string()
        ],
    )? != 1
    {
        return Err(storage_error());
    }
    transaction.commit()?;
    Ok(DeleteResult {
        id: input.id,
        deleted: true,
        deactivated: false,
    })
}

fn read_deletable_debt(transaction: &Transaction<'_>, id: Id) -> Result<(String, Money)> {
    let (customer_name, original, remaining, linked, has_payments): (String, i64, i64, bool, bool) =
        transaction
            .query_row(
                "SELECT d.customer_name, d.original_amount_cents, d.remaining_balance_cents,
                        d.sale_id IS NOT NULL,
                        EXISTS(SELECT 1 FROM debt_payments p WHERE p.debt_id = d.id)
                 FROM debts d WHERE d.id = ?1",
                [id.value()],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| ApiError::new("not_found", "Debt was not found."))?;

    let amount = Money::from_cents(original).map_err(|_| storage_error())?;
    let remaining = Money::from_cents(remaining).map_err(|_| storage_error())?;
    let paid_to_date = amount.cents() - remaining.cents();
    if linked || has_payments || paid_to_date > 0 {
        return Err(ApiError::new(
            "protected_history",
            "Cannot delete a debt linked to a sale or with payment history.",
        ));
    }
    if paid_to_date < 0 {
        return Err(storage_error());
    }
    Ok((customer_name, amount))
}

fn read_editable_debt(transaction: &Transaction<'_>, id: Id) -> Result<Debt> {
    let debt = project_debt(transaction, id)?
        .ok_or_else(|| ApiError::new("not_found", "Debt was not found."))?;
    if debt.status == DebtStatus::Cancelled {
        return Err(ApiError::new("cancelled", "Cannot edit a cancelled debt."));
    }
    Ok(debt)
}

enum CustomerChange<'a> {
    ById(Id, Option<&'a str>),
    ByName(&'a str),
}

struct DebtEdit<'a> {
    customer: Option<CustomerChange<'a>>,
    notes: Option<&'a str>,
    balance: Option<(Money, Money)>,
}

impl<'a> DebtEdit<'a> {
    fn against(input: &'a DebtUpdate, current: &Debt) -> Result<Self> {
        let customer_name = input
            .customer_name
            .as_deref()
            .map(validate_customer_name)
            .transpose()?;
        let customer = match (input.customer_id, customer_name) {
            (Some(id), name)
                if Some(id) == current.customer_id
                    && name.is_none_or(|name| name == current.customer_name) =>
            {
                None
            }
            (Some(id), name) => Some(CustomerChange::ById(id, name)),
            (None, Some(name)) if name != current.customer_name => {
                Some(CustomerChange::ByName(name))
            }
            (None, _) => None,
        };
        let notes = input
            .notes
            .as_deref()
            .map(validate_notes)
            .transpose()?
            .filter(|notes| *notes != current.notes);
        let balance = input
            .original_amount
            .map(validate_original_amount)
            .transpose()?
            .filter(|amount| *amount != current.original_amount)
            .map(|amount| edited_balance(current, amount).map(|remaining| (amount, remaining)))
            .transpose()?;
        Ok(Self {
            customer,
            notes,
            balance,
        })
    }

    fn is_empty(&self) -> bool {
        self.customer.is_none() && self.notes.is_none() && self.balance.is_none()
    }

    fn validate_customer(&self, transaction: &Transaction<'_>) -> Result<()> {
        match self.customer {
            Some(CustomerChange::ById(id, expected_name)) => {
                let (account_name, _) = crate::customers::identity(transaction, id)?;
                check_account_name(expected_name, &account_name)?;
            }
            Some(CustomerChange::ByName(name)) => {
                crate::customers::legacy_customer(transaction, name)?;
            }
            None => {}
        }
        Ok(())
    }

    fn apply(&self, transaction: &Transaction<'_>, current: &Debt, actor_id: Id) -> Result<()> {
        let mut details = Map::new();
        let mut assignments = vec!["updated_at = ?6", "customer_id=COALESCE(?8,customer_id)"];
        let mut new_owner = None;
        let mut new_name = None;
        if let Some(change) = &self.customer {
            let (owner, name) = match *change {
                CustomerChange::ById(id, expected_name) => {
                    let owner = crate::customers::resolve(transaction, actor_id, Some(id), "")?;
                    let (account_name, _) = crate::customers::identity(transaction, owner)?;
                    check_account_name(expected_name, &account_name)?;
                    (owner, account_name)
                }
                CustomerChange::ByName(name) => {
                    let owner = crate::customers::resolve(transaction, actor_id, None, name)?;
                    let (account_name, _) = crate::customers::identity(transaction, owner)?;
                    (owner, account_name)
                }
            };
            assignments.push("customer_name = ?1");
            details.insert(
                "customer_id".into(),
                json!({"from": current.customer_id, "to": owner}),
            );
            details.insert(
                "customer_name".into(),
                json!({"from": current.customer_name, "to": name}),
            );
            new_owner = Some(owner);
            new_name = Some(name);
        }
        if let Some(notes) = self.notes {
            assignments.push("notes = ?2");
            details.insert("notes".into(), json!({"from": current.notes, "to": notes}));
        }
        let (original, remaining, status) = if let Some((original, remaining)) = self.balance {
            assignments.extend([
                "original_amount_cents = ?3",
                "remaining_balance_cents = ?4",
                "status = ?5",
            ]);
            details.insert(
                "original_amount".into(),
                json!({"from": current.original_amount, "to": original}),
            );
            let status = if remaining == Money::ZERO {
                "paid"
            } else {
                "open"
            };
            (
                Some(original.cents()),
                Some(remaining.cents()),
                Some(status),
            )
        } else {
            (None, None, None)
        };
        self.check_credit_limit(transaction, current, new_owner)?;
        let now = UtcMicros::now();
        // Keep numbered parameter slots fixed while assigning only the edited columns.
        if transaction.execute(
            &format!("UPDATE debts SET {} WHERE id = ?7", assignments.join(", ")),
            params![
                new_name.as_deref(),
                self.notes,
                original,
                remaining,
                status,
                now.value(),
                current.id.value(),
                new_owner.map(Id::value)
            ],
        )? != 1
        {
            return Err(storage_error());
        }
        if transaction.execute(
            "INSERT INTO audit_log (user_id, action, entity_type, entity_id, occurred_at, details_json)
             VALUES (?1, 'update', 'debt', ?2, ?3, ?4)",
            params![actor_id.value(), current.id.value(), now.value(), json!(details).to_string()],
        )? != 1
        {
            return Err(storage_error());
        }
        Ok(())
    }

    /// The customer's credit limit applies to what this edit adds to a balance. A debt that moves
    /// to another customer adds all it still owes to that customer. A debt that stays adds only
    /// its increase, because the old amount is already in the balance. Lowering a debt or editing
    /// its notes adds nothing, so the limit never refuses it, even for a customer already over.
    fn check_credit_limit(
        &self,
        transaction: &Transaction<'_>,
        current: &Debt,
        new_owner: Option<Id>,
    ) -> Result<()> {
        let remaining = self
            .balance
            .map_or(current.remaining_balance, |(_, remaining)| remaining);
        let (owner, added) = match new_owner.filter(|owner| Some(*owner) != current.customer_id) {
            Some(owner) => (owner, remaining.cents()),
            None => match current.customer_id {
                Some(owner) => (owner, remaining.cents() - current.remaining_balance.cents()),
                None => return Ok(()),
            },
        };
        if added <= 0 {
            return Ok(());
        }
        let added = Money::from_cents(added).map_err(|_| storage_error())?;
        crate::customers::check_debt_credit(transaction, owner, added)
    }
}

fn edited_balance(current: &Debt, original: Money) -> Result<Money> {
    if current.sale.is_some() {
        return Err(ApiError::new(
            "linked_amount_immutable",
            "Cannot change the amount of a sale-linked debt.",
        ));
    }
    let paid_to_date = current
        .original_amount
        .cents()
        .checked_sub(current.remaining_balance.cents())
        .and_then(|cents| Money::from_cents(cents).ok())
        .ok_or_else(storage_error)?;
    if original < paid_to_date {
        return Err(ApiError::new(
            "below_paid",
            "New amount cannot be less than what was already paid.",
        ));
    }
    original
        .cents()
        .checked_sub(paid_to_date.cents())
        .and_then(|cents| Money::from_cents(cents).ok())
        .ok_or_else(storage_error)
}

fn check_account_name(expected_name: Option<&str>, account_name: &str) -> Result<()> {
    if expected_name.is_some_and(|name| name != account_name) {
        return Err(ApiError::validation(
            "customer_id",
            "Customer name does not match the selected account.",
        ));
    }
    Ok(())
}

fn validate_customer_name(value: &str) -> Result<&str> {
    let name = value.trim();
    if name.is_empty() {
        return Err(ApiError::validation(
            "customer_name",
            "Enter a customer name.",
        ));
    }
    if name.chars().take(256).count() > 255 {
        return Err(ApiError::validation(
            "customer_name",
            "Use at most 255 characters.",
        ));
    }
    Ok(name)
}

fn validate_notes(value: &str) -> Result<&str> {
    let notes = value.trim();
    if notes.chars().take(4001).count() > 4000 {
        return Err(ApiError::validation(
            "notes",
            "Use at most 4000 characters.",
        ));
    }
    Ok(notes)
}

fn validate_original_amount(amount: Money) -> Result<Money> {
    amount
        .positive()
        .map_err(|_| ApiError::validation("original_amount", "Amount must be positive."))
}

fn check_retry(
    transaction: &Transaction<'_>,
    actor: &PosUser,
    reference: &str,
    request: &ManualDebtRequest<'_>,
) -> Result<(String, Option<DebtCreated>)> {
    let canonical = request.canonical_json()?;
    let replay = match operations::retry(transaction, actor, DEBT_CREATE, reference, &canonical)? {
        None => None,
        Some(OperationResult::Debt(mut saved))
            if !saved.duplicate
                && saved.debt.created_by == Some(actor.id)
                && request.customer_id.map_or_else(
                    || {
                        saved
                            .debt
                            .customer_name
                            .eq_ignore_ascii_case(request.customer_name)
                    },
                    |id| saved.debt.customer_id == Some(id),
                )
                && saved.debt.notes == request.notes
                && saved.debt.original_amount == request.original_amount
                && saved.debt.remaining_balance == request.original_amount
                && saved.debt.status == DebtStatus::Open
                && saved.debt.sale.is_none()
                && saved.debt.created_at == saved.debt.updated_at
                && saved.debt.payments.is_empty() =>
        {
            saved.duplicate = true;
            Some(saved)
        }
        Some(_) => return Err(storage_error()),
    };
    Ok((canonical, replay))
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}
