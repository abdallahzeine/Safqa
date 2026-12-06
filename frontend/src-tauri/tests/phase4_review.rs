//! Gaps found when Phase 4 (backups and restore safety) was reviewed.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, wait_for};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The one dataset folder that holds this shop's automatic copies.
fn daily_folder(shop: &Shop) -> PathBuf {
    let database = std::fs::read_dir(shop.root().join("backups/daily"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::read_dir(database)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn copy_count(shop: &mut Shop) -> usize {
    shop.call("daily_copies_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .len()
}

#[test]
fn the_first_staff_settings_and_customer_write_of_each_day_makes_the_daily_copy() {
    let mut shop = Shop::new();
    let days = [
        "2026-11-22T06:00:00.000000Z",
        "2026-11-23T06:00:00.000000Z",
        "2026-11-24T06:00:00.000000Z",
        "2026-11-25T06:00:00.000000Z",
        "2026-11-26T06:00:00.000000Z",
    ];
    let writes: [(&str, Value); 5] = [
        (
            "user_create",
            json!({"username":"sara","password":"password1","role":"user"}),
        ),
        ("user_update", json!({"id":2, "is_active":false})),
        ("settings_save", json!({"values": {"language": "en"}})),
        ("customer_create", json!({"name":"Ali","phone":"079222"})),
        (
            "auth_reset_password",
            json!({"user_id":2, "new_password":"password3"}),
        ),
    ];
    for (day, (command, input)) in days.iter().zip(writes) {
        shop.freeze_clock(day);
        let before = copy_count(&mut shop);
        shop.call(command, input).unwrap();
        assert_eq!(copy_count(&mut shop), before + 1, "{command} on {day}");
    }
}

#[test]
fn pending_requests_are_kept_in_a_file_per_person_and_survive_a_restart() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    assert_eq!(
        shop.call("pending_operations_load", json!({})).unwrap(),
        Value::Null
    );
    let saved = r#"{"operations":[1]}"#;
    assert_eq!(
        shop.call("pending_operations_save", json!({"value": saved}))
            .unwrap(),
        Value::Null
    );

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("pending_operations_load", json!({})).unwrap(),
        json!(saved)
    );
    shop.login("sara", "password2");
    assert_eq!(
        shop.call("pending_operations_load", json!({})).unwrap(),
        Value::Null
    );

    shop.login(OWNER, OWNER_PASSWORD);
    shop.call("pending_operations_save", json!({"value": null}))
        .unwrap();
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("pending_operations_load", json!({})).unwrap(),
        Value::Null
    );
    let huge = "x".repeat(1024 * 1024 + 1);
    assert_eq!(
        shop.call("pending_operations_save", json!({"value": huge})),
        Err("validation".into())
    );
    shop.logout();
    assert_eq!(
        shop.call("pending_operations_load", json!({})),
        Err("unauthenticated".into())
    );
}

#[test]
fn half_written_copies_are_cleared_and_never_reported_as_strangers() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let external = tempfile::tempdir().unwrap();
    shop.select_second_backup_folder(external.path()).unwrap();

    let primary = daily_folder(&shop);
    let relative = primary
        .strip_prefix(shop.paths.backups.join("daily"))
        .unwrap()
        .to_owned();
    let secondary = external.path().join("Safqa-backups").join(&relative);
    std::fs::create_dir_all(&secondary).unwrap();
    let primary_leftover = primary.join(format!(
        ".safqa-manual-{}.sqlite3.pending",
        uuid::Uuid::new_v4()
    ));
    let secondary_leftover =
        secondary.join(format!(".safqa-copy-{}.pending", uuid::Uuid::new_v4()));
    std::fs::write(&primary_leftover, b"cut off").unwrap();
    std::fs::write(&secondary_leftover, b"cut off").unwrap();

    shop.freeze_clock("2026-11-23T06:00:00.000000Z");
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    assert!(!primary_leftover.exists());
    wait_for(|| !secondary_leftover.exists() && names(&secondary).len() == 1);

    // The worker runs jobs in order: once the next day's copy lands, every earlier job is done.
    shop.freeze_clock("2026-11-24T06:00:00.000000Z");
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    wait_for(|| names(&secondary).len() == 2);
    assert!(names(&primary).iter().all(|name| name.starts_with("auto-")));
    assert_eq!(shop.call("failure_log_list", json!({})).unwrap(), json!([]));
}

#[test]
fn a_shift_close_copy_also_goes_to_the_second_folder() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let external = tempfile::tempdir().unwrap();
    shop.select_second_backup_folder(external.path()).unwrap();
    let drawer = shop.open_drawer("10.00");
    shop.sell(&[(tea, 1, "1.50")], "1.50", "cash", None);
    let relative = daily_folder(&shop)
        .strip_prefix(shop.paths.backups.join("daily"))
        .unwrap()
        .to_owned();
    let secondary = external.path().join("Safqa-backups").join(relative);

    shop.freeze_clock("2026-11-22T09:00:00.000000Z");
    shop.call(
        "register_close",
        json!({"id":drawer,"counted_total":"11.50"}),
    )
    .unwrap();
    let newest = shop.call("daily_copies_list", json!({})).unwrap()[0]["name"]
        .as_str()
        .unwrap()
        .to_owned();
    wait_for(|| secondary.join(&newest).is_file());
    assert_eq!(
        std::fs::read(daily_folder(&shop).join(&newest)).unwrap(),
        std::fs::read(secondary.join(&newest)).unwrap()
    );
}

#[test]
fn a_shop_from_before_the_order_mark_gets_it_when_the_app_starts() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    let mark = shop.root().join("order-high-water");
    std::fs::remove_file(&mark).unwrap();

    shop.restart();
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), "2");
    // A lower mark is raised; a higher one is never lowered.
    std::fs::write(&mark, "1").unwrap();
    shop.restart();
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), "2");
    std::fs::write(&mark, "40").unwrap();
    shop.restart();
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), "40");
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None)["sale"]["order_number"],
        41
    );
}

#[test]
fn restore_lists_staff_turned_off_and_needs_no_confirmation_without_changes() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.call("user_update", json!({"id":2, "is_active":false}))
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let off = folder.path().join("off.sqlite3");
    shop.backup_to(&off).unwrap();

    shop.call("user_update", json!({"id":2, "is_active":true}))
        .unwrap();
    let preview = shop.restore_prepare_from(&off).unwrap();
    assert_eq!(
        preview["staff_changes"],
        json!([{"username":"sara","changes":["deactivated"]}])
    );
    shop.call(
        "candidate_discard",
        json!({"candidate_id":preview["candidate_id"]}),
    )
    .unwrap();

    let same = folder.path().join("same.sqlite3");
    shop.backup_to(&same).unwrap();
    let preview = shop.restore_prepare_from(&same).unwrap();
    assert_eq!(preview["staff_changes"], json!([]));
    shop.call(
        "restore_apply",
        json!({"candidate_id":preview["candidate_id"]}),
    )
    .unwrap();
}

#[test]
fn an_owner_whose_old_password_needs_updating_can_sign_in_while_the_daily_copy_fails() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use sha2::Sha256;

    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    shop.product("Tea", &[("Cup", "1.50")]);
    let daily = shop.paths.backups.join("daily");
    wait_for(|| std::fs::rename(&daily, shop.paths.backups.join("moved")).is_ok());
    std::fs::write(&daily, b"not a folder").unwrap();

    // A password hash brought over from the old shop data: Safqa upgrades it at sign-in.
    let mut digest = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(OWNER_PASSWORD.as_bytes(), b"oldSalt", 1000, &mut digest);
    let legacy = format!("pbkdf2_sha256$1000$oldSalt${}", STANDARD.encode(digest));
    let database = rusqlite::Connection::open(&shop.paths.database).unwrap();
    database
        .execute(
            "UPDATE users SET password_hash=?1 WHERE username=?2",
            (&legacy, OWNER),
        )
        .unwrap();

    shop.freeze_clock("2026-11-23T06:00:00.000000Z");
    shop.login(OWNER, OWNER_PASSWORD);
    let hash: String = database
        .query_row(
            "SELECT password_hash FROM users WHERE username=?1",
            [OWNER],
            |row| row.get(0),
        )
        .unwrap();
    // Not upgraded today; the next sign-in after a good copy upgrades it.
    assert_eq!(hash, legacy);
    assert_eq!(
        shop.call("failure_log_list", json!({})).unwrap()[0]["kind"],
        "daily_backup_failed"
    );
}

fn is_arabic(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
}

/// A file saved in the wrong encoding turns Arabic letters into "?", into the replacement
/// character, or into Latin look-alikes such as "Ø§". Arabic asks with "؟", never "?".
fn lost_arabic_letters(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let near_arabic = |i: usize| {
        let before = chars[..i].iter().rev().find(|c| **c != ' ');
        let after = chars[i + 1..].iter().find(|c| **c != ' ');
        before.is_some_and(|c| is_arabic(*c)) || after.is_some_and(|c| is_arabic(*c))
    };
    let mojibake = |pair: &[char]| {
        matches!(pair[0], 'Ø' | 'Ù' | 'Ú' | 'Û')
            && (('\u{0080}'..='\u{02FF}').contains(&pair[1])
                || ('\u{2010}'..='\u{203A}').contains(&pair[1]))
    };
    line.contains('\u{FFFD}')
        || line.contains("\"???")
        || line.contains("???\"")
        || chars.iter().enumerate().any(|(i, c)| *c == '?' && near_arabic(i))
        || chars.windows(2).any(mojibake)
}

#[test]
fn the_lost_letter_check_catches_question_marks_replacement_characters_and_mojibake() {
    assert!(lost_arabic_letters(r#"Ar => "???? ????","#));
    assert!(lost_arabic_letters(r#"Ar => "اختر ?لمجلد","#));
    assert!(lost_arabic_letters("Ar => \"نسخ \u{FFFD}\","));
    assert!(lost_arabic_letters(r#"Ar => "Ø§Ø®ØªØ±","#));
    assert!(!lost_arabic_letters(r#"Ar => "هل تريد المتابعة؟","#));
    assert!(!lost_arabic_letters(
        r#"receipt_setting(t, "shop_name", "صفقة", &mut keys)?;"#
    ));
}

#[test]
fn arabic_texts_in_rust_were_not_saved_as_question_marks() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut broken = Vec::new();
    let mut folders = vec![source];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (number, line) in text.lines().enumerate() {
                if lost_arabic_letters(line) {
                    broken.push(format!("{}:{}", path.display(), number + 1));
                }
            }
        }
    }
    assert_eq!(broken, Vec::<String>::new());
}
