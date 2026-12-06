ALTER TABLE sales ADD COLUMN cash_received_cents INTEGER
  CHECK (cash_received_cents IS NULL OR cash_received_cents BETWEEN 0 AND 999999999999);
