//! Numbers, currencies and times the way a document prints them: "4,000.00", "-1,000.00",
//! "4,000.00 SYP" and "23/11/2026 15:54". Pure; the shop's time zone and currency come from its
//! settings.

use chrono_tz::Tz;

use crate::{
    dto::Language,
    error::Result,
    time::{UtcMicros, local_text},
};

/// The currency a shop has when none is saved. The screen falls back to it too.
const DEFAULT_CURRENCY: &str = "SYP";

/// The symbols an Arabic document uses instead of the code. The screen has the same table
/// (`ARABIC_CURRENCY_SYMBOLS` in frontend/src/utils/format.ts), and
/// tests/fixtures/currency-labels.json keeps the two from drifting apart.
///
/// TRY is not here on purpose. The screen shows "₺", but the receipt font has no such glyph, so
/// the paper would get an empty box. A code that is not listed prints as its code, which is what
/// TRY does.
const ARABIC_SYMBOLS: [(&str, &str); 9] = [
    ("SYP", "ل.س"),
    ("USD", "$"),
    ("EUR", "€"),
    ("SAR", "ر.س"),
    ("AED", "د.إ"),
    ("EGP", "ج.م"),
    ("JOD", "د.أ"),
    ("KWD", "د.ك"),
    ("QAR", "ر.ق"),
];

/// How a document names the shop's currency, given the saved `currency` setting: the code in
/// English, and in Arabic the symbol when there is one, else the code. Blank means SYP, and the
/// code is trimmed and upper-cased, as on the screen.
pub fn currency_label(setting: &str, language: Language) -> String {
    let setting = setting.trim();
    let code = if setting.is_empty() {
        DEFAULT_CURRENCY.to_owned()
    } else {
        setting.to_uppercase()
    };
    match language {
        Language::En => code,
        Language::Ar => ARABIC_SYMBOLS
            .iter()
            .find(|(known, _)| *known == code)
            .map_or(code, |(_, symbol)| (*symbol).to_owned()),
    }
}

/// A wire amount followed by the currency label: "4,000.00 SYP", or in Arabic the same with the
/// number isolated left-to-right (U+2066 … U+2069, both invisible) so a minus sign stays in front
/// of it, and a right-to-left mark (U+200F) in front so the label is drawn at the number's left
/// whatever it is made of (a symbol such as "$" has no letters to give the direction).
pub fn money_with_currency(wire: &str, label: &str, language: Language) -> String {
    let amount = money_text(wire);
    match language {
        Language::En => format!("{amount} {label}"),
        Language::Ar => format!("\u{200F}\u{2066}{amount}\u{2069} {label}"),
    }
}

/// A wire amount ("77500.50", "-1000.00") with the thousands grouped: "77,500.50".
/// The two decimals are kept as they are.
pub fn money_text(wire: &str) -> String {
    let (sign, unsigned) = wire
        .strip_prefix('-')
        .map_or(("", wire), |rest| ("-", rest));
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, "00"));
    let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{sign}{grouped}.{fraction}")
}

/// A stored UTC time as the shop's local "day/month/year hour:minute".
pub fn time_text(at: UtcMicros, zone: Tz) -> Result<String> {
    local_text(at, zone, "%d/%m/%Y %H:%M")
}
