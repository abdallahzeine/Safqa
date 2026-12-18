#![cfg(windows)]

use rusqlite::{Connection, functions::FunctionFlags, types::ValueRef};

pub(crate) fn literal_search_term(search: Option<&str>) -> Option<&str> {
    search.map(str::trim).filter(|value| !value.is_empty())
}

fn is_arabic_mark_or_tatweel(ch: char) -> bool {
    matches!(
        ch,
        '\u{0610}'..='\u{061A}'
            | '\u{0640}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{06D6}'..='\u{06DC}'
            | '\u{06DF}'..='\u{06E4}'
            | '\u{06E7}'..='\u{06E8}'
            | '\u{06EA}'..='\u{06ED}'
    )
}

/// Normalize a name or search term the same way the UI's `foldName` does:
/// lower case, drop Arabic marks and tatweel, unify alef/taa marbuta/alef maqsura,
/// trim, and collapse whitespace runs to one ASCII space.
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    for ch in text.to_lowercase().chars() {
        if is_arabic_mark_or_tatweel(ch) {
            continue;
        }
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        let mapped = match ch {
            '\u{0622}' | '\u{0623}' | '\u{0625}' => '\u{0627}',
            '\u{0629}' => '\u{0647}',
            '\u{0649}' => '\u{064A}',
            other => other,
        };
        out.push(mapped);
    }
    out
}

pub(crate) fn register_sql_functions(connection: &Connection) -> rusqlite::Result<()> {
    connection.create_scalar_function(
        "fold",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| match ctx.get_raw(0) {
            ValueRef::Null => Ok(None),
            value => {
                let text = value.as_str().map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(0, value.data_type(), Box::new(error))
                })?;
                Ok(Some(fold(text)))
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_matches_the_shared_contract_table() {
        let cases = [
            ("  أحمد  ", "احمد"),
            ("فاطمة", "فاطمه"),
            ("مصطفى", "مصطفي"),
            ("مُحَمَّد", "محمد"),
            ("شـــاي", "شاي"),
            ("Ahmad   ALI", "ahmad ali"),
            ("", ""),
            ("إبراهيم", "ابراهيم"),
            ("آية", "ايه"),
            ("  شاي  ـ  أخضر  ", "شاي اخضر"),
        ];
        for (input, expected) in cases {
            assert_eq!(fold(input), expected, "input: {input:?}");
        }
    }

    #[test]
    fn sql_fold_returns_null_for_null_and_folds_text() {
        let conn = Connection::open_in_memory().expect("in-memory db");
        register_sql_functions(&conn).expect("register fold");

        let null_result: Option<String> = conn
            .query_row("SELECT fold(NULL)", [], |row| row.get(0))
            .expect("fold(NULL)");
        assert_eq!(null_result, None);

        let folded: Option<String> = conn
            .query_row("SELECT fold(?1)", ["  أحمد  "], |row| row.get(0))
            .expect("fold text");
        assert_eq!(folded.as_deref(), Some("احمد"));
    }
}
