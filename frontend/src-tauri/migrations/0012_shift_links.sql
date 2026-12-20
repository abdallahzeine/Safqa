-- A shift's Sales Report holds the rows that were saved while the shift was open, not the rows whose
-- time falls between its open and its close: the PC clock can be put back between shifts and
-- during one. Each sale, return or cancel, debt payment, payment reversal and hand-added debt is
-- linked to the shift that was open when it was saved. NULL means no shift was open (a card sale
-- rung up with the drawer closed) or, for a row from before this step, that no shift's hours held it.
-- The shift of a payment on a sale's debt is the shift of its debt payment: a sale payment
-- made on a debt (`debt_payment_id`) is the same money and has no link of its own.
ALTER TABLE sales ADD COLUMN shift_id INTEGER REFERENCES register_sessions(id) ON DELETE RESTRICT;
ALTER TABLE sale_returns ADD COLUMN shift_id INTEGER REFERENCES register_sessions(id) ON DELETE RESTRICT;
ALTER TABLE debt_payments ADD COLUMN shift_id INTEGER REFERENCES register_sessions(id) ON DELETE RESTRICT;
ALTER TABLE debt_payments ADD COLUMN reversed_shift_id INTEGER REFERENCES register_sessions(id) ON DELETE RESTRICT;
ALTER TABLE debts ADD COLUMN hand_added_shift_id INTEGER REFERENCES register_sessions(id) ON DELETE RESTRICT;

CREATE INDEX sales_shift ON sales(shift_id, id);
CREATE INDEX sale_returns_shift ON sale_returns(shift_id, id);
CREATE INDEX debt_payments_shift ON debt_payments(shift_id, id);
CREATE INDEX debt_payments_reversed_shift ON debt_payments(reversed_shift_id, id);
CREATE INDEX debts_hand_added_shift ON debts(hand_added_shift_id, id);

-- BACKFILL
-- Link every existing row to the shift whose hours hold it: from its open up to and including its
-- close (a shift still open has no end). That is the shift whose Sales Report showed the row.
-- Where the hours of two shifts overlap, the earlier shift (the lower id) takes the row. A row
-- outside every shift's hours stays NULL. The legacy import runs these statements again after it
-- copies its rows.
UPDATE sales SET shift_id = (
    SELECT s.id FROM register_sessions s
    WHERE sales.occurred_at >= s.opened_at
      AND (s.closed_at IS NULL OR sales.occurred_at <= MAX(s.closed_at, s.opened_at))
    ORDER BY s.id LIMIT 1);

UPDATE sale_returns SET shift_id = (
    SELECT s.id FROM register_sessions s
    WHERE sale_returns.occurred_at >= s.opened_at
      AND (s.closed_at IS NULL OR sale_returns.occurred_at <= MAX(s.closed_at, s.opened_at))
    ORDER BY s.id LIMIT 1);

UPDATE debt_payments SET shift_id = (
    SELECT s.id FROM register_sessions s
    WHERE debt_payments.occurred_at >= s.opened_at
      AND (s.closed_at IS NULL OR debt_payments.occurred_at <= MAX(s.closed_at, s.opened_at))
    ORDER BY s.id LIMIT 1);

UPDATE debt_payments SET reversed_shift_id = (
    SELECT s.id FROM register_sessions s
    WHERE debt_payments.reversed_at >= s.opened_at
      AND (s.closed_at IS NULL OR debt_payments.reversed_at <= MAX(s.closed_at, s.opened_at))
    ORDER BY s.id LIMIT 1)
WHERE reversed_at IS NOT NULL;

UPDATE debts SET hand_added_shift_id = (
    SELECT s.id FROM register_sessions s
    WHERE debts.created_at >= s.opened_at
      AND (s.closed_at IS NULL OR debts.created_at <= MAX(s.closed_at, s.opened_at))
    ORDER BY s.id LIMIT 1)
WHERE sale_id IS NULL;
