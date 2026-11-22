-- Normative planning artifact, 2026-11-16. Not applied to the application.
-- Copy to frontend/src-tauri/migrations/0001_initial.sql during Phase 1.
-- Connection PRAGMAs and transaction/version handling belong to db.rs.
-- All *_at values are signed INTEGER UTC microseconds since Unix epoch.
-- All *_cents values are signed INTEGER; writable amounts max 999999999999.

CREATE TABLE users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    first_name TEXT NOT NULL DEFAULT '',
    last_name TEXT NOT NULL DEFAULT '',
    email TEXT NOT NULL DEFAULT '',
    is_staff INTEGER NOT NULL CHECK (is_staff IN (0,1)),
    is_active INTEGER NOT NULL CHECK (is_active IN (0,1)),
    is_superuser INTEGER NOT NULL CHECK (is_superuser IN (0,1)),
    date_joined INTEGER NOT NULL,
    last_login INTEGER
) STRICT;

CREATE TABLE user_profiles (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('admin','user')),
    must_change_password INTEGER NOT NULL CHECK (must_change_password IN (0,1))
) STRICT;

CREATE TABLE products (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    category TEXT NOT NULL DEFAULT '',
    price_cents INTEGER NOT NULL CHECK (price_cents BETWEEN 1 AND 999999999999),
    is_active INTEGER NOT NULL CHECK (is_active IN (0,1)),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE product_variants (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    price_cents INTEGER NOT NULL CHECK (price_cents BETWEEN 1 AND 999999999999),
    is_active INTEGER NOT NULL CHECK (is_active IN (0,1)),
    sort_order INTEGER NOT NULL CHECK (sort_order >= 0)
) STRICT;

CREATE TABLE sales (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    order_number INTEGER NOT NULL UNIQUE CHECK (order_number > 0),
    occurred_at INTEGER NOT NULL,
    total_cents INTEGER NOT NULL CHECK (total_cents BETWEEN 0 AND 999999999999),
    status TEXT NOT NULL CHECK (status IN ('paid','partial','debt')),
    method TEXT NOT NULL CHECK (method IN ('cash','card','other')),
    amount_paid_cents INTEGER NOT NULL CHECK (amount_paid_cents BETWEEN 0 AND 999999999999),
    remaining_cents INTEGER NOT NULL CHECK (remaining_cents BETWEEN 0 AND 999999999999),
    created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    is_cancelled INTEGER NOT NULL CHECK (is_cancelled IN (0,1)),
    client_reference TEXT UNIQUE,
    notes TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE TABLE sale_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    sale_id INTEGER NOT NULL REFERENCES sales(id) ON DELETE RESTRICT,
    product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    product_name TEXT NOT NULL,
    variant_id INTEGER REFERENCES product_variants(id) ON DELETE RESTRICT,
    variant_name TEXT NOT NULL DEFAULT '',
    unit_price_cents INTEGER NOT NULL CHECK (unit_price_cents BETWEEN 0 AND 999999999999),
    quantity INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 100000),
    line_total_cents INTEGER NOT NULL CHECK (line_total_cents BETWEEN 0 AND 999999999999)
) STRICT;

CREATE TABLE debts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    customer_name TEXT NOT NULL,
    sale_id INTEGER REFERENCES sales(id) ON DELETE RESTRICT,
    original_amount_cents INTEGER NOT NULL CHECK (original_amount_cents BETWEEN 0 AND 999999999999),
    remaining_balance_cents INTEGER NOT NULL CHECK (remaining_balance_cents BETWEEN 0 AND 999999999999),
    status TEXT NOT NULL CHECK (status IN ('open','paid','cancelled')),
    notes TEXT NOT NULL DEFAULT '',
    created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE debt_payments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    debt_id INTEGER NOT NULL REFERENCES debts(id) ON DELETE RESTRICT,
    amount_cents INTEGER NOT NULL CHECK (amount_cents BETWEEN 1 AND 999999999999),
    method TEXT NOT NULL CHECK (method IN ('cash','card','other')),
    occurred_at INTEGER NOT NULL,
    recorded_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    client_reference TEXT UNIQUE
) STRICT;

CREATE TABLE sale_payments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    sale_id INTEGER NOT NULL REFERENCES sales(id) ON DELETE RESTRICT,
    amount_cents INTEGER NOT NULL CHECK (amount_cents BETWEEN 1 AND 999999999999),
    method TEXT NOT NULL CHECK (method IN ('cash','card','other')),
    occurred_at INTEGER NOT NULL,
    recorded_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    debt_payment_id INTEGER UNIQUE REFERENCES debt_payments(id) ON DELETE RESTRICT
) STRICT;

CREATE TABLE register_sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    status TEXT NOT NULL CHECK (status IN ('open','closed')),
    opened_at INTEGER NOT NULL,
    closed_at INTEGER,
    opening_float_cents INTEGER NOT NULL CHECK (opening_float_cents BETWEEN 0 AND 999999999999),
    closing_count_cents INTEGER CHECK (closing_count_cents BETWEEN 0 AND 999999999999),
    expected_total_cents INTEGER CHECK (expected_total_cents BETWEEN -999999999999 AND 999999999999),
    difference_cents INTEGER CHECK (difference_cents BETWEEN -999999999999 AND 999999999999),
    opened_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    closed_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    opening_note TEXT NOT NULL DEFAULT '',
    closing_note TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE UNIQUE INDEX one_open_register ON register_sessions(status) WHERE status = 'open';

CREATE TABLE register_movements (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES register_sessions(id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('sale','debt_payment','cash_in','cash_out')),
    amount_cents INTEGER NOT NULL CHECK (amount_cents BETWEEN 1 AND 999999999999),
    reason TEXT NOT NULL DEFAULT '',
    sale_id INTEGER REFERENCES sales(id) ON DELETE SET NULL,
    sale_payment_id INTEGER REFERENCES sale_payments(id) ON DELETE SET NULL,
    debt_payment_id INTEGER REFERENCES debt_payments(id) ON DELETE SET NULL,
    method TEXT NOT NULL DEFAULT 'cash',
    created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    occurred_at INTEGER NOT NULL
) STRICT;

CREATE TABLE audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
    action TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id INTEGER CHECK (entity_id >= 0),
    occurred_at INTEGER NOT NULL,
    details_json TEXT NOT NULL CHECK (json_valid(details_json))
) STRICT;

CREATE TABLE settings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    key TEXT NOT NULL UNIQUE,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

-- Application metadata, not additional legacy data sets.
CREATE TABLE schema_migrations (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    sha256 TEXT NOT NULL,
    applied_at INTEGER NOT NULL
) STRICT;

CREATE TABLE app_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;

-- A receipt is inserted in the SAME transaction as the successful mutation.
-- No pending/failed rows; no pruning while the corresponding business data exists.
CREATE TABLE operation_receipts (
    client_reference TEXT PRIMARY KEY,
    command TEXT NOT NULL CHECK (command IN (
        'sale_create','debt_create','debt_payment_create',
        'register_open','cash_movement_create'
    )),
    actor_id INTEGER NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    request_json TEXT NOT NULL CHECK (json_valid(request_json)),
    response_json TEXT NOT NULL CHECK (json_valid(response_json)),
    created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX products_name ON products(name, id);
CREATE INDEX products_category ON products(category, id);
CREATE INDEX variants_product ON product_variants(product_id, sort_order, id);
CREATE INDEX sales_occurred ON sales(occurred_at, id);
CREATE INDEX sale_items_sale ON sale_items(sale_id, id);
CREATE INDEX sale_items_product ON sale_items(product_id);
CREATE INDEX sale_items_variant ON sale_items(variant_id);
CREATE INDEX sale_payments_sale ON sale_payments(sale_id, occurred_at, id);
CREATE INDEX sale_payments_occurred ON sale_payments(occurred_at, id);
CREATE INDEX debts_customer ON debts(lower(trim(customer_name)), id);
CREATE INDEX debts_status ON debts(status, created_at, id);
CREATE INDEX debts_sale ON debts(sale_id, id);
CREATE INDEX debt_payments_debt ON debt_payments(debt_id, occurred_at, id);
CREATE INDEX debt_payments_occurred ON debt_payments(occurred_at, id);
CREATE INDEX sessions_opened ON register_sessions(opened_at, id);
CREATE INDEX movements_session ON register_movements(session_id, occurred_at, id);
CREATE INDEX movements_sale_payment ON register_movements(sale_payment_id);
CREATE INDEX movements_debt_payment ON register_movements(debt_payment_id);
CREATE INDEX audit_occurred ON audit_log(occurred_at, id);
CREATE INDEX audit_entity ON audit_log(entity_type, entity_id);

-- Intentionally absent: cross-row balance CHECKs, unique debts.sale_id,
-- required sale_items.variant_id, or inferred links for historical mirrors.
-- Services enforce valid NEW transitions; import preserves documented anomalies.
