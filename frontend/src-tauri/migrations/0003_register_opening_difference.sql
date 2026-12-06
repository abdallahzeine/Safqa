ALTER TABLE register_sessions ADD COLUMN opening_difference_cents INTEGER
    CHECK (opening_difference_cents BETWEEN -999999999999 AND 999999999999);
