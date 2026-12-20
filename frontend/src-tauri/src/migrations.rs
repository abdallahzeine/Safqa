pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sha256: &'static str,
    pub sql: &'static str,
}

// Applied migrations are immutable. Append a new file and entry for future changes.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "0001_initial.sql",
        sha256: "50dde074014b45c00c224d69e15dd6c89aa14ff6901aa3c5967a13db419c71f1",
        sql: include_str!("../migrations/0001_initial.sql"),
    },
    Migration {
        version: 2,
        name: "0002_cash_received.sql",
        sha256: "a92ddedb4fc6f4c107622baf07746dcabd644ae56247ca05153fab413ee0f45c",
        sql: include_str!("../migrations/0002_cash_received.sql"),
    },
    Migration {
        version: 3,
        name: "0003_register_opening_difference.sql",
        sha256: "de3feed55a87290d211031603079f0e7c8358b1cb471bff5ac4eb0ad481eb5df",
        sql: include_str!("../migrations/0003_register_opening_difference.sql"),
    },
    Migration {
        version: 4,
        name: "0004_sale_returns.sql",
        sha256: "a2641d46b38523b85eec76ce4a6414ca7cfade2d8282610150f55d6390861d2a",
        sql: include_str!("../migrations/0004_sale_returns.sql"),
    },
    Migration {
        version: 5,
        name: "0005_customers.sql",
        sha256: "64ac155f2cac3fd4f0f592e61bb4202cffe8b4bcba7c7d35ce9f283dd0ac6e71",
        sql: include_str!("../migrations/0005_customers.sql"),
    },
    Migration {
        version: 6,
        name: "0006_recovery_code.sql",
        sha256: "84694414d9fe1a3ea69d953f7b0c23914f0bf986cfdb3e200d7c8ee360ca77ba",
        sql: include_str!("../migrations/0006_recovery_code.sql"),
    },
    Migration {
        version: 7,
        name: "0007_receipt_texts.sql",
        sha256: "626bc2fcf118bf19393a7f1ee066161cd510d1abb796d598317489863ae0cf87",
        sql: include_str!("../migrations/0007_receipt_texts.sql"),
    },
    Migration {
        version: 8,
        name: "0008_speed_indexes.sql",
        sha256: "c1b5e7ff0de2ec0bdbd26f10f7d57c437627b0549fa977b16d169b428b6000ae",
        sql: include_str!("../migrations/0008_speed_indexes.sql"),
    },
    Migration {
        version: 9,
        name: "0009_sale_status.sql",
        sha256: "34dc4aa8c7507efe99bcebdb564dc22761aeb3c48bf8e0cd4bb15ddde37551ab",
        sql: include_str!("../migrations/0009_sale_status.sql"),
    },
    Migration {
        version: 10,
        name: "0010_password_attempts.sql",
        sha256: "ce18817a7b6285804e39596e43cae9163df7349138b5b6f8c14a0a9281451467",
        sql: include_str!("../migrations/0010_password_attempts.sql"),
    },
    Migration {
        version: 11,
        name: "0011_customer_payments.sql",
        sha256: "d345855a7d0687d70d2d4f99a6206dc0344b14078d8edde04bc2c9ba3a1944eb",
        sql: include_str!("../migrations/0011_customer_payments.sql"),
    },
    Migration {
        version: 12,
        name: "0012_shift_links.sql",
        sha256: "070edad828e16d823c4dc9bef04e46b2a7375c516270be0e179f24a951eba6b9",
        sql: include_str!("../migrations/0012_shift_links.sql"),
    },
];

pub const SCHEMA_VERSION: u32 = 12;
pub const APPLICATION_ID: i64 = 0x53465141;

/// The statements of migration 12 that link existing rows to the shift whose hours hold them. The
/// legacy import runs them again after it copies its rows, which come with no shift link.
pub(crate) fn shift_link_backfill() -> &'static str {
    MIGRATIONS[11]
        .sql
        .split_once("-- BACKFILL")
        .map_or("", |(_, statements)| statements)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The legacy import relies on the marker: without it nothing would be linked.
    #[test]
    fn the_shift_link_backfill_is_the_updates_after_the_marker_of_migration_12() {
        let statements = shift_link_backfill();
        assert!(statements.contains("UPDATE sales SET shift_id"));
        assert!(!statements.contains("ALTER TABLE"));
        assert_eq!(MIGRATIONS[11].name, "0012_shift_links.sql");
    }
}
