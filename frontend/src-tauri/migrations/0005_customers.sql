CREATE TABLE customers (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id BETWEEN 1 AND 9007199254740991),
    name TEXT NOT NULL,
    phone TEXT,
    note TEXT,
    credit_limit_cents INTEGER CHECK (credit_limit_cents BETWEEN 0 AND 999999999999),
    legacy_key TEXT UNIQUE
) STRICT;

ALTER TABLE debts ADD COLUMN customer_id INTEGER REFERENCES customers(id) ON DELETE RESTRICT;
INSERT INTO customers(name, legacy_key)
SELECT trim(MIN(customer_name)), lower(trim(customer_name))
FROM debts GROUP BY lower(trim(customer_name)) ORDER BY lower(trim(customer_name));
UPDATE debts SET customer_id=(SELECT id FROM customers WHERE legacy_key=lower(trim(debts.customer_name)));
CREATE INDEX debts_customer_id ON debts(customer_id, id);

CREATE TRIGGER assign_legacy_debt_customer AFTER INSERT ON debts
WHEN NEW.customer_id IS NULL
BEGIN
    INSERT INTO customers(name, legacy_key)
    VALUES(trim(NEW.customer_name), lower(trim(NEW.customer_name)))
    ON CONFLICT(legacy_key) DO NOTHING;
    UPDATE debts SET customer_id=(SELECT id FROM customers WHERE legacy_key=lower(trim(NEW.customer_name)))
    WHERE id=NEW.id;
END;

CREATE TRIGGER require_debt_customer BEFORE UPDATE OF customer_id ON debts
WHEN NEW.customer_id IS NULL
BEGIN
    SELECT RAISE(ABORT, 'customer_id is required');
END;

ALTER TABLE debt_payments ADD COLUMN reversed_at INTEGER;

ALTER TABLE operation_receipts RENAME TO previous_operation_receipts;
CREATE TABLE operation_receipts (
    client_reference TEXT PRIMARY KEY,
    command TEXT NOT NULL CHECK (command IN (
        'sale_create','debt_create','debt_payment_create','register_open','cash_movement_create',
        'sale_return','sale_cancel','customer_merge','debt_payment_move','debt_payment_reverse'
    )),
    actor_id INTEGER NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    request_json TEXT NOT NULL CHECK (json_valid(request_json)),
    response_json TEXT NOT NULL CHECK (json_valid(response_json)),
    created_at INTEGER NOT NULL
) STRICT;
INSERT INTO operation_receipts SELECT * FROM previous_operation_receipts;
DROP TABLE previous_operation_receipts;
