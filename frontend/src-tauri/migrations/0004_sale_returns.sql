ALTER TABLE operation_receipts RENAME TO previous_operation_receipts;

CREATE TABLE operation_receipts (
    client_reference TEXT PRIMARY KEY,
    command TEXT NOT NULL CHECK (command IN (
        'sale_create','debt_create','debt_payment_create',
        'register_open','cash_movement_create','sale_return','sale_cancel'
    )),
    actor_id INTEGER NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    request_json TEXT NOT NULL CHECK (json_valid(request_json)),
    response_json TEXT NOT NULL CHECK (json_valid(response_json)),
    created_at INTEGER NOT NULL
) STRICT;

INSERT INTO operation_receipts SELECT * FROM previous_operation_receipts;
DROP TABLE previous_operation_receipts;

CREATE TABLE sale_returns (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id BETWEEN 1 AND 9007199254740991),
    sale_id INTEGER NOT NULL REFERENCES sales(id) ON DELETE RESTRICT,
    is_cancel INTEGER NOT NULL CHECK (is_cancel IN (0,1)),
    value_cents INTEGER NOT NULL CHECK (value_cents BETWEEN 0 AND 999999999999),
    debt_reduced_cents INTEGER NOT NULL CHECK (debt_reduced_cents >= 0),
    cash_cents INTEGER NOT NULL CHECK (cash_cents >= 0),
    card_cents INTEGER NOT NULL CHECK (card_cents >= 0),
    other_cents INTEGER NOT NULL CHECK (other_cents >= 0),
    drawer_cash_cents INTEGER NOT NULL CHECK (drawer_cash_cents BETWEEN 0 AND cash_cents),
    reason TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 120),
    actor_id INTEGER NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    occurred_at INTEGER NOT NULL,
    client_reference TEXT NOT NULL UNIQUE,
    CHECK (value_cents = debt_reduced_cents + cash_cents + card_cents + other_cents)
) STRICT;

CREATE INDEX sale_returns_sale ON sale_returns(sale_id, id);
CREATE INDEX sale_returns_occurred ON sale_returns(occurred_at, id);
CREATE UNIQUE INDEX sale_returns_cancel ON sale_returns(sale_id) WHERE is_cancel=1;

CREATE TABLE sale_return_lines (
    return_id INTEGER NOT NULL REFERENCES sale_returns(id) ON DELETE RESTRICT,
    item_id INTEGER NOT NULL REFERENCES sale_items(id) ON DELETE RESTRICT,
    quantity INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 100000),
    value_cents INTEGER NOT NULL CHECK (value_cents BETWEEN 0 AND 999999999999),
    PRIMARY KEY (return_id, item_id)
) STRICT;
