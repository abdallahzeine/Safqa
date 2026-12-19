-- A customer's payment over several debts is saved under its own command. The saved-operation
-- table only accepts the commands it lists, so it is rebuilt with that one added.
ALTER TABLE operation_receipts RENAME TO previous_operation_receipts;

CREATE TABLE operation_receipts (
    client_reference TEXT PRIMARY KEY,
    command TEXT NOT NULL CHECK (command IN (
        'sale_create','debt_create','debt_payment_create','customer_payment_create',
        'register_open','cash_movement_create','sale_return','sale_cancel',
        'customer_merge','debt_payment_move','debt_payment_reverse'
    )),
    actor_id INTEGER NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    request_json TEXT NOT NULL CHECK (json_valid(request_json)),
    response_json TEXT NOT NULL CHECK (json_valid(response_json)),
    created_at INTEGER NOT NULL
) STRICT;

INSERT INTO operation_receipts SELECT * FROM previous_operation_receipts;
DROP TABLE previous_operation_receipts;
