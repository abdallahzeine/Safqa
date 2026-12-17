CREATE TABLE sale_receipt_texts (
    sale_id INTEGER PRIMARY KEY REFERENCES sales(id) ON DELETE RESTRICT,
    shop_name TEXT NOT NULL,
    receipt_header TEXT NOT NULL,
    receipt_footer TEXT NOT NULL,
    cashier_name TEXT,
    customer_name TEXT,
    customer_phone TEXT
) STRICT;

CREATE TABLE return_receipt_texts (
    return_id INTEGER PRIMARY KEY REFERENCES sale_returns(id) ON DELETE RESTRICT,
    shop_name TEXT NOT NULL,
    receipt_header TEXT NOT NULL,
    receipt_footer TEXT NOT NULL,
    cashier_name TEXT,
    customer_name TEXT,
    customer_phone TEXT
) STRICT;
