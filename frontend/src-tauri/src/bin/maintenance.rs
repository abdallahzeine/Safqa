use safqa::{
    command_inventory,
    db::{self, Paths},
    development, dto,
    error::{ApiError, Result},
    maintenance_data,
    money::{self, Money},
    state::{Mode, Store},
    time::{self, Period, UtcMicros},
};
use serde_json::{Value, json};
use std::{env, io::Write, path::Path};

#[cfg(windows)]
#[path = "maintenance/dispatch.rs"]
mod dispatch;

fn invalid() -> ApiError {
    ApiError::validation("arguments", "Invalid maintenance arguments.")
}

fn number<T: std::str::FromStr>(value: &str) -> Result<T> {
    value.parse().map_err(|_| invalid())
}

fn database_paths(args: &[String]) -> Result<(&str, Paths)> {
    let (dev_dir, database) = match (args[0].as_str(), args[2].as_str()) {
        ("--dev-dir", "--db") => (&args[1], &args[3]),
        ("--db", "--dev-dir") => (&args[3], &args[1]),
        _ => return Err(invalid()),
    };
    let path = development::database_path(Path::new(dev_dir), Path::new(database))?;
    Ok((dev_dir, Paths::disposable(path)?))
}

fn database_command(args: &[String]) -> Result<Value> {
    #[cfg(windows)]
    if let [_, _, _, _, route, name, flag, input] = args
        && route == "command"
        && flag == "--input"
    {
        let command = dispatch::Command::parse(name)?;
        let (dev_dir, paths) = database_paths(args)?;
        return command.run(Path::new(dev_dir), paths, Path::new(input));
    }

    if args.len() != 5 && !(args.len() == 7 && args[4] == "import" && args[5] == "--source") {
        return Err(invalid());
    }
    let (dev_dir, paths) = database_paths(args)?;
    if args.len() == 7 {
        return maintenance_data::import(Path::new(dev_dir), &paths, Path::new(&args[6]));
    }
    match args[4].as_str() {
        "dump" => maintenance_data::dump(Path::new(dev_dir), &paths),
        "dump-financial" => maintenance_data::dump_financial(Path::new(dev_dir), &paths),
        #[cfg(windows)]
        "exec-sql" => dispatch::exec_sql(Path::new(dev_dir), &paths),
        "init" => {
            if db::replacement_pending(&paths)? {
                return Err(ApiError::new(
                    "recovery_required",
                    "Storage recovery is required.",
                ));
            }
            // Schema fixture only: no owner/defaults/bootstrap or live activation.
            let identity = db::initialize_disposable(&paths.database)?;
            Ok(
                json!({"initialized":true,"identity":identity,"owner_created":false,"disposable_only":true}),
            )
        }
        "inspect" => {
            if db::replacement_pending(&paths)? {
                return Err(ApiError::new(
                    "recovery_required",
                    "Storage recovery is required.",
                ));
            }
            let database = db::open_existing(&paths)
                .map_err(|_| ApiError::new("recovery_required", "Database validation failed."))?;
            db::inspection_json(&database)
        }
        "status" | "retry" => {
            let mut store = Store::startup(paths);
            // The public retry is Recovery-only; otherwise report the actual startup status.
            let status = if args[4] == "retry" && matches!(store.mode, Mode::Recovery(_)) {
                store.recovery_retry()?
            } else {
                store.status()?
            };
            serde_json::to_value(status).map_err(|_| ApiError::internal())
        }
        _ => Err(invalid()),
    }
}

fn run(args: Vec<String>) -> Result<Value> {
    match args.first().map(String::as_str).ok_or_else(invalid)? {
        "prepare-dir" if args.len() == 2 => {
            development::prepare_dir(Path::new(&args[1]))?;
            Ok(json!({"prepared":true}))
        }
        "inventory" if args.len() == 1 => Ok(command_inventory::inventory()),
        "money" if (2..=3).contains(&args.len()) => {
            let amount: Money = args[1].parse()?;
            let total = if args.len() == 3 {
                amount.checked_mul(number(&args[2])?)?
            } else {
                amount
            };
            Ok(json!({"cents":total.cents(),"amount":total.to_string()}))
        }
        "sum" if args.len() >= 2 => {
            let values = args[1..]
                .iter()
                .map(|value| number::<i64>(value))
                .collect::<Result<Vec<_>>>()?;
            Ok(json!({"amount":money::format_cents(money::checked_sum(values)?)}))
        }
        "average" if args.len() == 3 => {
            let average = money::average_cents(number(&args[1])?, number(&args[2])?)?;
            Ok(json!({"amount":money::format_cents(average)}))
        }
        "instant" if args.len() == 2 => {
            let instant = UtcMicros::parse(&args[1])?;
            Ok(json!({"micros":instant.value(),"utc":instant.wire()?}))
        }
        "period" if (2..=3).contains(&args.len()) => {
            let value = serde_json::from_str(&args[1]).map_err(|_| invalid())?;
            let period: Period = dto::decode(value)?;
            let now = if args.len() == 3 {
                UtcMicros::parse(&args[2])?
            } else {
                UtcMicros::now()
            };
            serde_json::to_value(time::resolve(&period, now)?).map_err(|_| ApiError::internal())
        }
        "--dev-dir" | "--db" => database_command(&args),
        _ => Err(invalid()),
    }
}

fn emit(value: &impl serde::Serialize) -> Result<()> {
    let mut output = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut output, value).map_err(|_| ApiError::internal())?;
    output.write_all(b"\n")?;
    Ok(())
}

fn main() {
    let result = env::args_os()
        .skip(1)
        .map(|value| value.into_string().map_err(|_| invalid()))
        .collect::<Result<Vec<_>>>()
        .and_then(run);
    let code = match result {
        Ok(value) => {
            if emit(&value).is_ok() {
                0
            } else {
                1
            }
        }
        Err(error) => {
            let _ = emit(&error);
            1
        }
    };
    std::process::exit(code);
}
