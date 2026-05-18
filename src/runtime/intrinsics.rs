use std::cell::RefCell;
use std::fs;
use std::f64::consts::E;
use std::process::Command;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::runtime::array::ArrayValue;
use crate::runtime::automation::AutomationHost;
use crate::runtime::conversion::{
    convert_value, currency_to_f64, f64_to_currency, normalize_integer, normalize_long,
};
use crate::runtime::date::{
    DateTimeFormat, current_date_serial, current_time_serial, current_timer_seconds,
    current_timestamp_serial, date_add, date_diff, date_part, date_serial, day, format_date_time,
    hour, minute, month, month_name, second, serial_to_civil, serial_to_date_only,
    serial_to_time_only, time_serial, weekday, weekday_name, year,
};
use crate::runtime::dialog::{show_input_box, show_msg_box};
use crate::runtime::error_state::ErrorState;
use crate::runtime::file_system::FileSystemState;
use crate::runtime::object::ObjectRef;
use crate::runtime::value::{Value, VariantValue};
use crate::semantic::library::unsupported_intrinsic_message;
use crate::semantic::symbols::Intrinsic;
use crate::semantic::types::TypeSymbol;
use crate::vm::{VmError, VmResult};

pub fn invoke_intrinsic(
    intrinsic: Intrinsic,
    args: Vec<Value>,
    output: &mut Vec<String>,
    err_state: &mut ErrorState,
    files: &mut FileSystemState,
    automation_host: &dyn AutomationHost,
) -> VmResult<Value> {
    match intrinsic {
        Intrinsic::DebugPrint => {
            let line = args
                .into_iter()
                .map(display_value)
                .collect::<VmResult<Vec<_>>>()?
                .join(" ");
            println!("{line}");
            output.push(line);
            Ok(Value::Void)
        }
        Intrinsic::Abs => unary_numeric_like(intrinsic, &args, |v| v.abs()),
        Intrinsic::Atn => unary_double(intrinsic, &args, f64::atan),
        Intrinsic::Cos => unary_double(intrinsic, &args, f64::cos),
        Intrinsic::CreateObject => create_object(&args, automation_host),
        Intrinsic::Exp => unary_double(intrinsic, &args, |v| E.powf(v)),
        Intrinsic::Fix => fix_like(intrinsic, &args),
        Intrinsic::Int => unary_double(intrinsic, &args, f64::floor),
        Intrinsic::Log => unary_double(intrinsic, &args, f64::ln),
        Intrinsic::Rnd => rnd(&args),
        Intrinsic::Sgn => sgn(&args),
        Intrinsic::Sin => unary_double(intrinsic, &args, f64::sin),
        Intrinsic::Sqr => unary_double(intrinsic, &args, f64::sqrt),
        Intrinsic::Tan => unary_double(intrinsic, &args, f64::tan),
        Intrinsic::Asc | Intrinsic::AscB | Intrinsic::AscW => asc(intrinsic, &args),
        Intrinsic::Chr | Intrinsic::ChrB | Intrinsic::ChrW => chr(intrinsic, &args),
        Intrinsic::Format => format_intrinsic(&args),
        Intrinsic::FormatDateTime => format_date_time_intrinsic(&args),
        Intrinsic::FormatCurrency => format_currency_intrinsic(&args),
        Intrinsic::FormatNumber => format_number_intrinsic(&args),
        Intrinsic::FormatPercent => format_percent_intrinsic(&args),
        Intrinsic::Hex => radix_string(intrinsic, &args, 16),
        Intrinsic::InStr => instr(&args),
        Intrinsic::InStrB => instr_b(&args),
        Intrinsic::InStrRev => instr_rev(&args),
        Intrinsic::Join => join(&args),
        Intrinsic::LCase => string_map(intrinsic, &args, |value| value.to_ascii_lowercase()),
        Intrinsic::Left => left_like(intrinsic, &args, false),
        Intrinsic::LeftB => left_like(intrinsic, &args, true),
        Intrinsic::Len => len_like(intrinsic, &args, false),
        Intrinsic::LenB => len_like(intrinsic, &args, true),
        Intrinsic::LTrim => string_map(intrinsic, &args, |value| value.trim_start().to_string()),
        Intrinsic::Mid => mid_like(intrinsic, &args, false),
        Intrinsic::MidB => mid_like(intrinsic, &args, true),
        Intrinsic::Oct => radix_string(intrinsic, &args, 8),
        Intrinsic::Replace => replace(&args),
        Intrinsic::Right => right_like(intrinsic, &args, false),
        Intrinsic::RightB => right_like(intrinsic, &args, true),
        Intrinsic::RTrim => string_map(intrinsic, &args, |value| value.trim_end().to_string()),
        Intrinsic::Space => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::String(
                " ".repeat(as_long(args[0].clone())?.max(0) as usize).into(),
            ))
        }
        Intrinsic::Split => split(&args),
        Intrinsic::Str => str_fn(&args),
        Intrinsic::StrComp => str_comp(&args),
        Intrinsic::StrConv => str_conv(&args),
        Intrinsic::StringFn => string_fn(&args),
        Intrinsic::StrReverse => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::String(
                as_string(args[0].clone())?
                    .chars()
                    .rev()
                    .collect::<String>()
                    .into(),
            ))
        }
        Intrinsic::Trim => string_map(intrinsic, &args, |value| value.trim().to_string()),
        Intrinsic::UCase => string_map(intrinsic, &args, |value| value.to_ascii_uppercase()),
        Intrinsic::CBool => {
            require_arity(intrinsic, &args, 1)?;
            convert_value(args[0].clone(), TypeSymbol::Boolean)
        }
        Intrinsic::CByte => Err(VmError::runtime(unsupported_intrinsic_message(intrinsic))),
        Intrinsic::CCur => {
            require_arity(intrinsic, &args, 1)?;
            convert_value(args[0].clone(), TypeSymbol::Currency)
        }
        Intrinsic::CDate => {
            require_arity(intrinsic, &args, 1)?;
            convert_value(args[0].clone(), TypeSymbol::Date)
        }
        Intrinsic::CDec => {
            require_arity(intrinsic, &args, 1)?;
            convert_value(args[0].clone(), TypeSymbol::Decimal)
        }
        Intrinsic::CVErr => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Variant(VariantValue::Error(
                as_long(args[0].clone())? as i32,
            )))
        }
        Intrinsic::Choose => choose(&args),
        Intrinsic::CDbl => {
            require_arity(intrinsic, &args, 1)?;
            convert_value(args[0].clone(), TypeSymbol::Double)
        }
        Intrinsic::CInt => {
            require_arity(intrinsic, &args, 1)?;
            convert_value(args[0].clone(), TypeSymbol::Integer)
        }
        Intrinsic::CLng => {
            require_arity(intrinsic, &args, 1)?;
            convert_value(args[0].clone(), TypeSymbol::Long)
        }
        Intrinsic::CSng => {
            require_arity(intrinsic, &args, 1)?;
            convert_value(args[0].clone(), TypeSymbol::Single)
        }
        Intrinsic::CStr => {
            require_arity(intrinsic, &args, 1)?;
            convert_value(args[0].clone(), TypeSymbol::String)
        }
        Intrinsic::CVar => {
            require_arity(intrinsic, &args, 1)?;
            convert_value(args[0].clone(), TypeSymbol::Variant)
        }
        Intrinsic::Val => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Double(val(&as_string(args[0].clone())?)))
        }
        Intrinsic::CollectionAdd => collection_add(&args),
        Intrinsic::CollectionCount => collection_count(&args),
        Intrinsic::CollectionItem => collection_item(&args),
        Intrinsic::CollectionRemove => collection_remove(&args),
        Intrinsic::Array => array_fn(args),
        Intrinsic::Filter => filter(&args),
        Intrinsic::LBound => bound(&args, true),
        Intrinsic::UBound => bound(&args, false),
        Intrinsic::IsArray => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Boolean(is_array_value(&args[0])))
        }
        Intrinsic::IsDate => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Boolean(
                convert_value(args[0].clone(), TypeSymbol::Date).is_ok(),
            ))
        }
        Intrinsic::IsEmpty => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Boolean(matches!(
                args[0],
                Value::Variant(VariantValue::Empty)
            )))
        }
        Intrinsic::IsError => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Boolean(matches!(
                args[0],
                Value::Variant(VariantValue::Error(_))
            )))
        }
        Intrinsic::IsMissing => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Boolean(false))
        }
        Intrinsic::IsNull => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Boolean(matches!(
                args[0],
                Value::Variant(VariantValue::Null)
            )))
        }
        Intrinsic::IsNumeric => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Boolean(
                convert_value(args[0].clone(), TypeSymbol::Double).is_ok(),
            ))
        }
        Intrinsic::IsObject => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Boolean(matches!(
                args[0],
                Value::Object(_) | Value::Variant(VariantValue::Object(_))
            )))
        }
        Intrinsic::TypeName => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::String(type_name(&args[0]).into()))
        }
        Intrinsic::VarType => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Long(var_type_code(&args[0]) as i64))
        }
        Intrinsic::Close => close_file(files, &args),
        Intrinsic::Kill => kill_file(&args),
        Intrinsic::Command => {
            require_arity(intrinsic, &args, 0)?;
            Ok(Value::String(Rc::from("")))
        }
        Intrinsic::Date => {
            require_arity(intrinsic, &args, 0)?;
            Ok(Value::Date(current_date_serial()?))
        }
        Intrinsic::Now => {
            require_arity(intrinsic, &args, 0)?;
            Ok(Value::Date(current_timestamp_serial()?))
        }
        Intrinsic::Time => {
            require_arity(intrinsic, &args, 0)?;
            Ok(Value::Date(current_time_serial()?))
        }
        Intrinsic::DateValue => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Date(serial_to_date_only(as_date(args[0].clone())?)))
        }
        Intrinsic::TimeValue => {
            require_arity(intrinsic, &args, 1)?;
            Ok(Value::Date(serial_to_time_only(as_date(args[0].clone())?)))
        }
        Intrinsic::DateAdd => date_add_intrinsic(&args),
        Intrinsic::DateDiff => date_diff_intrinsic(&args),
        Intrinsic::DatePart => date_part_intrinsic(&args),
        Intrinsic::DateSerial => date_serial_intrinsic(&args),
        Intrinsic::Day => component_long(Intrinsic::Day, &args, |value| i64::from(day(value))),
        Intrinsic::DoEvents => Ok(Value::Long(0)),
        Intrinsic::DDB => ddb(&args),
        Intrinsic::FV => fv(&args),
        Intrinsic::IPmt => ipmt(&args),
        Intrinsic::IRR => irr(&args),
        Intrinsic::MIRR => mirr(&args),
        Intrinsic::NPer => nper(&args),
        Intrinsic::NPV => npv(&args),
        Intrinsic::Pmt => pmt(&args),
        Intrinsic::PPmt => ppmt(&args),
        Intrinsic::PV => pv(&args),
        Intrinsic::QBColor => qbcolor(&args),
        Intrinsic::Rate => rate(&args),
        Intrinsic::RGB => rgb(&args),
        Intrinsic::SLN => sln(&args),
        Intrinsic::SYD => syd(&args),
        Intrinsic::IIf => iif(&args),
        Intrinsic::Hour => component_long(Intrinsic::Hour, &args, |value| i64::from(hour(value))),
        Intrinsic::Minute => {
            component_long(Intrinsic::Minute, &args, |value| i64::from(minute(value)))
        }
        Intrinsic::Month => {
            component_long(Intrinsic::Month, &args, |value| i64::from(month(value)))
        }
        Intrinsic::MonthName => month_name_intrinsic(&args),
        Intrinsic::Second => {
            component_long(Intrinsic::Second, &args, |value| i64::from(second(value)))
        }
        Intrinsic::Timer => {
            require_arity(intrinsic, &args, 0)?;
            Ok(Value::Single(current_timer_seconds()?))
        }
        Intrinsic::TimeSerial => time_serial_intrinsic(&args),
        Intrinsic::Weekday => weekday_intrinsic(&args),
        Intrinsic::WeekdayName => weekday_name_intrinsic(&args),
        Intrinsic::Year => component_long(Intrinsic::Year, &args, |value| i64::from(year(value))),
        Intrinsic::EOF => eof(files, &args),
        Intrinsic::Environ => environ(&args),
        Intrinsic::FileAttr => file_attr(files, &args),
        Intrinsic::FileDateTime => file_date_time(files, &args),
        Intrinsic::FileLen => file_len(files, &args),
        Intrinsic::FreeFile => {
            require_arity(intrinsic, &args, 0)?;
            Ok(Value::Long(i64::from(files.free_file())))
        }
        Intrinsic::GetAttr => get_attr(files, &args),
        Intrinsic::GetObject => get_object(&args, automation_host),
        Intrinsic::Get | Intrinsic::Put => Err(VmError::runtime(
            "Get/Put are executed through the VM file-transfer path",
        )),
        Intrinsic::VarPtr | Intrinsic::StrPtr | Intrinsic::ObjPtr => Err(VmError::runtime(
            "VarPtr/StrPtr/ObjPtr are executed through the VM pointer path",
        )),
        Intrinsic::Input => input(files, &args, false),
        Intrinsic::InputB => input(files, &args, true),
        Intrinsic::InputBox => input_box(&args, output),
        Intrinsic::LineInput => line_input(files, &args),
        Intrinsic::Loc => loc(files, &args),
        Intrinsic::LOF => lof(files, &args),
        Intrinsic::MsgBox => msg_box(&args, output),
        Intrinsic::Open => open_file(files, &args),
        Intrinsic::Print => print_file(files, &args),
        Intrinsic::Reset => {
            require_arity(intrinsic, &args, 0)?;
            files.reset()?;
            Ok(Value::Void)
        }
        Intrinsic::Seek => seek(files, &args),
        Intrinsic::SetAttr => set_attr(files, &args),
        Intrinsic::Shell => shell(&args),
        Intrinsic::Switch => switch(&args),
        Intrinsic::Write => write_file(files, &args),
        Intrinsic::ErrNumber => {
            require_arity(intrinsic, &args, 0)?;
            Ok(Value::Long(err_state.number))
        }
        Intrinsic::ErrDescription => {
            require_arity(intrinsic, &args, 0)?;
            Ok(Value::String(err_state.description.clone().into()))
        }
        Intrinsic::ErrClear => {
            require_arity(intrinsic, &args, 0)?;
            err_state.clear();
            Ok(Value::Void)
        }
        Intrinsic::ErrRaise => {
            if args.is_empty() {
                return Err(VmError::runtime("Err.Raise requires at least 1 argument"));
            }
            let number = match convert_value(args[0].clone(), TypeSymbol::Long)? {
                Value::Long(n) => n,
                _ => 0,
            };
            let _source = if let Some(v) = args.get(1) {
                as_string(v.clone()).unwrap_or_default()
            } else {
                String::new()
            };
            let description = if let Some(v) = args.get(2) {
                as_string(v.clone()).unwrap_or_default()
            } else {
                String::new()
            };
            err_state.number = number;
            err_state.description = description.clone();
            Err(VmError::runtime(format!(
                "VBA runtime error {number}: {description}"
            )))
        }
        Intrinsic::Dir => {
            let path = if let Some(v) = args.first() {
                as_string(v.clone()).unwrap_or_default()
            } else {
                String::new()
            };
            if path.is_empty() {
                Ok(Value::String(Rc::from("")))
            } else if std::path::Path::new(&path).exists() {
                Ok(Value::String(path.into()))
            } else {
                Ok(Value::String(Rc::from("")))
            }
        }
    }
}

fn require_arity(intrinsic: Intrinsic, args: &[Value], expected: usize) -> VmResult<()> {
    if args.len() != expected {
        return Err(VmError::runtime(format!(
            "{intrinsic:?} expects {expected} argument(s) but got {}",
            args.len()
        )));
    }
    Ok(())
}

fn require_arity_range(
    intrinsic: Intrinsic,
    args: &[Value],
    min: usize,
    max: usize,
) -> VmResult<()> {
    if !(min..=max).contains(&args.len()) {
        return Err(VmError::runtime(format!(
            "{intrinsic:?} expects between {min} and {max} argument(s) but got {}",
            args.len()
        )));
    }
    Ok(())
}

fn format_date_time_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::FormatDateTime, args, 1, 2)?;
    let serial = as_date(args[0].clone())?;
    let style = if args.len() == 2 {
        match as_long(args[1].clone())? {
            1 => DateTimeFormat::LongDate,
            2 => DateTimeFormat::ShortDate,
            3 => DateTimeFormat::LongTime,
            4 => DateTimeFormat::ShortTime,
            _ => DateTimeFormat::GeneralDate,
        }
    } else {
        DateTimeFormat::GeneralDate
    };
    Ok(Value::String(format_date_time(serial, style).into()))
}

fn format_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Format, args, 1, 2)?;
    if args.len() == 1 {
        return Ok(Value::String(display_value(args[0].clone())?.into()));
    }
    let pattern = as_string(args[1].clone())?;
    Ok(Value::String(
        format_value_with_pattern(args[0].clone(), pattern.as_str())?.into(),
    ))
}

fn format_currency_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::FormatCurrency, args, 1, 5)?;
    let decimals = optional_decimal_digits(args, 1)?.unwrap_or(4);
    let include_leading_digit = optional_bool_setting(args, 2)?.unwrap_or(true);
    let use_parens = optional_bool_setting(args, 3)?.unwrap_or(false);
    let group_digits = optional_bool_setting(args, 4)?.unwrap_or(true);
    Ok(Value::String(
        format_numeric_options(
            args[0].clone(),
            NumericFormatSpec {
                decimals,
                group_digits,
                include_leading_digit,
                use_parens_for_negative: use_parens,
                percent: false,
            },
        )?
        .into(),
    ))
}

fn format_number_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::FormatNumber, args, 1, 5)?;
    let decimals = optional_decimal_digits(args, 1)?.unwrap_or(2);
    let include_leading_digit = optional_bool_setting(args, 2)?.unwrap_or(true);
    let use_parens = optional_bool_setting(args, 3)?.unwrap_or(false);
    let group_digits = optional_bool_setting(args, 4)?.unwrap_or(true);
    Ok(Value::String(
        format_numeric_options(
            args[0].clone(),
            NumericFormatSpec {
                decimals,
                group_digits,
                include_leading_digit,
                use_parens_for_negative: use_parens,
                percent: false,
            },
        )?
        .into(),
    ))
}

fn format_percent_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::FormatPercent, args, 1, 5)?;
    let decimals = optional_decimal_digits(args, 1)?.unwrap_or(2);
    let include_leading_digit = optional_bool_setting(args, 2)?.unwrap_or(true);
    let use_parens = optional_bool_setting(args, 3)?.unwrap_or(false);
    let group_digits = optional_bool_setting(args, 4)?.unwrap_or(true);
    Ok(Value::String(
        format_numeric_options(
            args[0].clone(),
            NumericFormatSpec {
                decimals,
                group_digits,
                include_leading_digit,
                use_parens_for_negative: use_parens,
                percent: true,
            },
        )?
        .into(),
    ))
}

fn date_add_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::DateAdd, args, 3)?;
    Ok(Value::Date(date_add(
        &as_string(args[0].clone())?,
        as_long(args[1].clone())?,
        as_date(args[2].clone())?,
    )?))
}

fn choose(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Choose, args, 2, usize::MAX)?;
    let index = as_long(args[0].clone())?;
    if index < 1 || index as usize >= args.len() {
        return Ok(Value::Variant(VariantValue::Null));
    }
    Ok(Value::Variant(args[index as usize].clone().into_variant()))
}

fn date_diff_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::DateDiff, args, 3, 5)?;
    let first_day = if args.len() >= 4 {
        as_long(args[3].clone())? as i32
    } else {
        1
    };
    Ok(Value::Long(date_diff(
        &as_string(args[0].clone())?,
        as_date(args[1].clone())?,
        as_date(args[2].clone())?,
        first_day,
    )?))
}

fn date_part_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::DatePart, args, 2, 4)?;
    let first_day = if args.len() >= 3 {
        as_long(args[2].clone())? as i32
    } else {
        1
    };
    Ok(Value::Long(date_part(
        &as_string(args[0].clone())?,
        as_date(args[1].clone())?,
        first_day,
    )?))
}

fn date_serial_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::DateSerial, args, 3)?;
    Ok(Value::Date(date_serial(
        as_long(args[0].clone())? as i32,
        as_long(args[1].clone())? as i32,
        as_long(args[2].clone())? as i32,
    )))
}

fn time_serial_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::TimeSerial, args, 3)?;
    Ok(Value::Date(time_serial(
        as_long(args[0].clone())? as i32,
        as_long(args[1].clone())? as i32,
        as_long(args[2].clone())? as i32,
    )))
}

fn ddb(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::DDB, args, 4, 5)?;
    let cost = as_double(args[0].clone())?;
    let salvage = as_double(args[1].clone())?;
    let life = positive_double(args[2].clone(), "life")?;
    let period = positive_double(args[3].clone(), "period")?;
    let factor = if args.len() == 5 {
        positive_double(args[4].clone(), "factor")?
    } else {
        2.0
    };

    let mut book_value = cost;
    let mut depreciation = 0.0;
    for _ in 1..=(period.floor().max(1.0) as usize) {
        depreciation = (book_value * factor / life).max(0.0);
        if book_value - depreciation < salvage {
            depreciation = (book_value - salvage).max(0.0);
        }
        book_value -= depreciation;
    }
    Ok(Value::Double(depreciation))
}

fn fv(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::FV, args, 3, 5)?;
    let rate = as_double(args[0].clone())?;
    let nper = as_double(args[1].clone())?;
    let payment = as_double(args[2].clone())?;
    let present = optional_double(args, 3)?.unwrap_or(0.0);
    let due = optional_due(args, 4)?.unwrap_or(0.0);
    Ok(Value::Double(financial_fv(
        rate, nper, payment, present, due,
    )))
}

fn ipmt(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::IPmt, args, 4, 6)?;
    let rate = as_double(args[0].clone())?;
    let period = positive_period(args[1].clone())?;
    let nper = positive_period(args[2].clone())?;
    let present = as_double(args[3].clone())?;
    let future = optional_double(args, 4)?.unwrap_or(0.0);
    let due = optional_due(args, 5)?.unwrap_or(0.0);
    let (_, interest) = period_payment_split(rate, period, nper, present, future, due)?;
    Ok(Value::Double(interest))
}

fn irr(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::IRR, args, 1, 2)?;
    let values = cashflows_from_value(&args[0])?;
    let guess = optional_double(args, 1)?.unwrap_or(0.1);
    Ok(Value::Double(solve_irr(&values, guess)?))
}

fn mirr(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::MIRR, args, 3)?;
    let values = cashflows_from_value(&args[0])?;
    let finance_rate = as_double(args[1].clone())?;
    let reinvest_rate = as_double(args[2].clone())?;
    Ok(Value::Double(mirr_value(
        &values,
        finance_rate,
        reinvest_rate,
    )?))
}

fn nper(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::NPer, args, 3, 5)?;
    let rate = as_double(args[0].clone())?;
    let payment = as_double(args[1].clone())?;
    let present = as_double(args[2].clone())?;
    let future = optional_double(args, 3)?.unwrap_or(0.0);
    let due = optional_due(args, 4)?.unwrap_or(0.0);
    let periods = if rate.abs() < f64::EPSILON {
        if payment.abs() < f64::EPSILON {
            return Err(VmError::runtime("payment cannot be zero when rate is zero"));
        }
        -(future + present) / payment
    } else {
        let annuity = payment * (1.0 + rate * due) / rate;
        let denominator = present + annuity;
        if denominator.abs() < f64::EPSILON || (1.0 + rate) <= 0.0 {
            return Err(VmError::runtime(
                "NPer inputs do not produce a real solution",
            ));
        }
        let growth = (annuity - future) / denominator;
        if growth <= 0.0 {
            return Err(VmError::runtime(
                "NPer inputs do not produce a real solution",
            ));
        }
        growth.ln() / (1.0 + rate).ln()
    };
    Ok(Value::Double(periods))
}

fn npv(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::NPV, args, 2, usize::MAX)?;
    let rate = as_double(args[0].clone())?;
    let cashflows = cashflows_from_args(&args[1..])?;
    Ok(Value::Double(
        cashflows
            .iter()
            .enumerate()
            .map(|(index, amount)| amount / (1.0 + rate).powi((index as i32) + 1))
            .sum(),
    ))
}

fn pmt(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Pmt, args, 3, 5)?;
    let rate = as_double(args[0].clone())?;
    let nper = as_double(args[1].clone())?;
    let present = as_double(args[2].clone())?;
    let future = optional_double(args, 3)?.unwrap_or(0.0);
    let due = optional_due(args, 4)?.unwrap_or(0.0);
    Ok(Value::Double(financial_pmt(
        rate, nper, present, future, due,
    )?))
}

fn ppmt(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::PPmt, args, 4, 6)?;
    let rate = as_double(args[0].clone())?;
    let period = positive_period(args[1].clone())?;
    let nper = positive_period(args[2].clone())?;
    let present = as_double(args[3].clone())?;
    let future = optional_double(args, 4)?.unwrap_or(0.0);
    let due = optional_due(args, 5)?.unwrap_or(0.0);
    let (principal, _) = period_payment_split(rate, period, nper, present, future, due)?;
    Ok(Value::Double(principal))
}

fn pv(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::PV, args, 3, 5)?;
    let rate = as_double(args[0].clone())?;
    let nper = as_double(args[1].clone())?;
    let payment = as_double(args[2].clone())?;
    let future = optional_double(args, 3)?.unwrap_or(0.0);
    let due = optional_due(args, 4)?.unwrap_or(0.0);
    Ok(Value::Double(financial_pv(
        rate, nper, payment, future, due,
    )))
}

fn qbcolor(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::QBColor, args, 1)?;
    let color = match as_long(args[0].clone())? {
        0 => 0,
        1 => 8_388_608,
        2 => 32_768,
        3 => 8_421_376,
        4 => 128,
        5 => 8_388_736,
        6 => 32_896,
        7 => 12_632_256,
        8 => 8_421_504,
        9 => 16_711_680,
        10 => 65_280,
        11 => 16_776_960,
        12 => 255,
        13 => 16_711_935,
        14 => 65_535,
        15 => 16_777_215,
        _ => return Err(VmError::runtime("QBColor index must be between 0 and 15")),
    };
    Ok(Value::Long(color))
}

fn rate(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Rate, args, 3, 6)?;
    let nper = as_double(args[0].clone())?;
    let payment = as_double(args[1].clone())?;
    let present = as_double(args[2].clone())?;
    let future = optional_double(args, 3)?.unwrap_or(0.0);
    let due = optional_due(args, 4)?.unwrap_or(0.0);
    let guess = optional_double(args, 5)?.unwrap_or(0.1);
    Ok(Value::Double(solve_rate(
        nper, payment, present, future, due, guess,
    )?))
}

fn rgb(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::RGB, args, 3)?;
    let red = as_long(args[0].clone())?.clamp(0, 255);
    let green = as_long(args[1].clone())?.clamp(0, 255);
    let blue = as_long(args[2].clone())?.clamp(0, 255);
    Ok(Value::Long(red | (green << 8) | (blue << 16)))
}

fn sln(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::SLN, args, 3)?;
    let cost = as_double(args[0].clone())?;
    let salvage = as_double(args[1].clone())?;
    let life = positive_double(args[2].clone(), "life")?;
    Ok(Value::Double((cost - salvage) / life))
}

fn syd(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::SYD, args, 4)?;
    let cost = as_double(args[0].clone())?;
    let salvage = as_double(args[1].clone())?;
    let life = positive_double(args[2].clone(), "life")?;
    let period = positive_double(args[3].clone(), "period")?;
    let sum = life * (life + 1.0) / 2.0;
    Ok(Value::Double(
        (cost - salvage) * (life - period + 1.0) / sum,
    ))
}

fn component_long(intrinsic: Intrinsic, args: &[Value], f: impl Fn(f64) -> i64) -> VmResult<Value> {
    require_arity(intrinsic, args, 1)?;
    Ok(Value::Long(f(as_date(args[0].clone())?)))
}

fn weekday_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Weekday, args, 1, 2)?;
    let first_day = if args.len() == 2 {
        as_long(args[1].clone())? as i32
    } else {
        1
    };
    Ok(Value::Long(i64::from(weekday(
        as_date(args[0].clone())?,
        first_day,
    ))))
}

fn weekday_name_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::WeekdayName, args, 1, 3)?;
    let weekday_index = as_long(args[0].clone())?;
    let abbreviate = if args.len() >= 2 {
        as_bool(args[1].clone())?
    } else {
        false
    };
    let first_day = if args.len() == 3 {
        as_long(args[2].clone())? as i32
    } else {
        1
    };
    let base = date_serial(2024, 1, 7) + (weekday_index - 1) as f64;
    Ok(Value::String(
        weekday_name(base, abbreviate, first_day).into(),
    ))
}

fn month_name_intrinsic(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::MonthName, args, 1, 2)?;
    let month_value = as_long(args[0].clone())?.clamp(1, 12) as u32;
    let abbreviate = if args.len() == 2 {
        as_bool(args[1].clone())?
    } else {
        false
    };
    Ok(Value::String(month_name(month_value, abbreviate).into()))
}

fn unary_double(intrinsic: Intrinsic, args: &[Value], f: impl Fn(f64) -> f64) -> VmResult<Value> {
    require_arity(intrinsic, args, 1)?;
    Ok(Value::Double(f(as_double(args[0].clone())?)))
}

fn unary_numeric_like(
    intrinsic: Intrinsic,
    args: &[Value],
    f: impl Fn(f64) -> f64,
) -> VmResult<Value> {
    require_arity(intrinsic, args, 1)?;
    match args[0].clone() {
        Value::Integer(v) => Ok(Value::Integer(normalize_integer(f(v as f64) as i64)?)),
        Value::Long(v) => Ok(Value::Long(normalize_long(f(v as f64) as i64)?)),
        Value::Single(v) => Ok(Value::Single(f(v as f64) as f32)),
        Value::Double(v) => Ok(Value::Double(f(v))),
        Value::Date(v) => Ok(Value::Date(f(v))),
        Value::Currency(v) => Ok(Value::Currency(f64_to_currency(f(currency_to_f64(v)))?)),
        Value::Decimal(v) => Ok(Value::Decimal(f(v))),
        Value::Variant(VariantValue::Empty) => Ok(Value::Variant(VariantValue::Integer(
            normalize_integer(f(0.0) as i64)?,
        ))),
        Value::Variant(VariantValue::Integer(v)) => Ok(Value::Variant(VariantValue::Integer(
            normalize_integer(f(v as f64) as i64)?,
        ))),
        Value::Variant(VariantValue::Long(v)) => Ok(Value::Variant(VariantValue::Long(
            normalize_long(f(v as f64) as i64)?,
        ))),
        Value::Variant(VariantValue::Single(v)) => {
            Ok(Value::Variant(VariantValue::Single(f(v as f64) as f32)))
        }
        Value::Variant(VariantValue::Double(v)) => Ok(Value::Variant(VariantValue::Double(f(v)))),
        Value::Variant(VariantValue::Date(v)) => Ok(Value::Variant(VariantValue::Date(f(v)))),
        Value::Variant(VariantValue::Currency(v)) => Ok(Value::Variant(VariantValue::Currency(
            f64_to_currency(f(currency_to_f64(v)))?,
        ))),
        Value::Variant(VariantValue::Decimal(v)) => Ok(Value::Variant(VariantValue::Decimal(f(v)))),
        other => unary_numeric_like(intrinsic, &[convert_value(other, TypeSymbol::Double)?], f),
    }
}

fn fix_like(intrinsic: Intrinsic, args: &[Value]) -> VmResult<Value> {
    require_arity(intrinsic, args, 1)?;
    let trunc = |value: f64| {
        if value.is_sign_negative() {
            value.ceil()
        } else {
            value.floor()
        }
    };
    match args[0].clone() {
        Value::Integer(value) => Ok(Value::Integer(value)),
        Value::Long(value) => Ok(Value::Long(value)),
        Value::Single(value) => Ok(Value::Single(trunc(f64::from(value)) as f32)),
        Value::Double(value) => Ok(Value::Double(trunc(value))),
        Value::Date(value) => Ok(Value::Date(trunc(value))),
        Value::Currency(value) => Ok(Value::Currency(value)),
        Value::Decimal(value) => Ok(Value::Decimal(trunc(value))),
        Value::Variant(VariantValue::Empty) => Ok(Value::Variant(VariantValue::Integer(0))),
        Value::Variant(VariantValue::Integer(value)) => {
            Ok(Value::Variant(VariantValue::Integer(value)))
        }
        Value::Variant(VariantValue::Long(value)) => Ok(Value::Variant(VariantValue::Long(value))),
        Value::Variant(VariantValue::Single(value)) => Ok(Value::Variant(VariantValue::Single(
            trunc(f64::from(value)) as f32,
        ))),
        Value::Variant(VariantValue::Double(value)) => {
            Ok(Value::Variant(VariantValue::Double(trunc(value))))
        }
        Value::Variant(VariantValue::Date(value)) => {
            Ok(Value::Variant(VariantValue::Date(trunc(value))))
        }
        Value::Variant(VariantValue::Currency(value)) => {
            Ok(Value::Variant(VariantValue::Currency(value)))
        }
        Value::Variant(VariantValue::Decimal(value)) => {
            Ok(Value::Variant(VariantValue::Decimal(trunc(value))))
        }
        other => {
            let value = as_double(other)?;
            Ok(Value::Double(trunc(value)))
        }
    }
}

fn rnd(args: &[Value]) -> VmResult<Value> {
    if args.len() > 1 {
        return Err(VmError::runtime("Rnd expects zero or one argument"));
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| VmError::runtime("system time is unavailable"))?
        .subsec_nanos();
    Ok(Value::Single((nanos as f64 / 1_000_000_000f64) as f32))
}

fn sgn(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::Sgn, args, 1)?;
    let value = as_double(args[0].clone())?;
    let sign = if value > 0.0 {
        1
    } else if value < 0.0 {
        -1
    } else {
        0
    };
    Ok(Value::Long(sign))
}

fn asc(intrinsic: Intrinsic, args: &[Value]) -> VmResult<Value> {
    require_arity(intrinsic, args, 1)?;
    let text = as_string(args[0].clone())?;
    let Some(ch) = text.chars().next() else {
        return Err(VmError::runtime("Asc expects a non-empty string"));
    };
    Ok(Value::Long(match intrinsic {
        Intrinsic::AscB => text.as_bytes()[0] as i64,
        _ => ch as i64,
    }))
}

fn chr(intrinsic: Intrinsic, args: &[Value]) -> VmResult<Value> {
    require_arity(intrinsic, args, 1)?;
    let code = as_long(args[0].clone())?;
    let value = match intrinsic {
        Intrinsic::ChrB => char::from_u32((code & 0xFF) as u32),
        _ => char::from_u32(code as u32),
    }
    .ok_or_else(|| VmError::runtime("invalid character code"))?;
    Ok(Value::String(value.to_string().into()))
}

fn radix_string(intrinsic: Intrinsic, args: &[Value], radix: u32) -> VmResult<Value> {
    require_arity(intrinsic, args, 1)?;
    let value = as_long(args[0].clone())?;
    let unsigned = if value < 0 {
        value.unsigned_abs()
    } else {
        value as u64
    };
    let mut text = match radix {
        8 => format!("{unsigned:o}"),
        16 => format!("{unsigned:X}"),
        _ => unreachable!(),
    };
    if value < 0 {
        text = format!("-{text}");
    }
    Ok(Value::String(text.into()))
}

fn len_like(intrinsic: Intrinsic, args: &[Value], byte_count: bool) -> VmResult<Value> {
    require_arity(intrinsic, args, 1)?;
    let text = as_string(args[0].clone())?;
    let len = if byte_count {
        text.encode_utf16().count() * 2
    } else {
        text.chars().count()
    };
    Ok(Value::Long(len as i64))
}

fn to_utf16le_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .flat_map(|cp| cp.to_le_bytes())
        .collect()
}

fn from_utf16le_bytes(bytes: &[u8]) -> String {
    let len = bytes.len() / 2 * 2;
    let utf16: Vec<u16> = bytes[..len]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    String::from_utf16_lossy(&utf16)
}

fn left_like(intrinsic: Intrinsic, args: &[Value], by_bytes: bool) -> VmResult<Value> {
    require_arity(intrinsic, args, 2)?;
    let text = as_string(args[0].clone())?;
    let count = as_long(args[1].clone())?.max(0) as usize;
    let value = if by_bytes {
        let bytes = to_utf16le_bytes(&text);
        from_utf16le_bytes(&bytes[..count.min(bytes.len())])
    } else {
        text.chars().take(count).collect()
    };
    let _ = intrinsic;
    Ok(Value::String(value.into()))
}

fn right_like(intrinsic: Intrinsic, args: &[Value], by_bytes: bool) -> VmResult<Value> {
    require_arity(intrinsic, args, 2)?;
    let text = as_string(args[0].clone())?;
    let count = as_long(args[1].clone())?.max(0) as usize;
    let value = if by_bytes {
        let bytes = to_utf16le_bytes(&text);
        from_utf16le_bytes(&bytes[bytes.len().saturating_sub(count)..])
    } else {
        let chars = text.chars().collect::<Vec<_>>();
        chars[chars.len().saturating_sub(count)..].iter().collect()
    };
    let _ = intrinsic;
    Ok(Value::String(value.into()))
}

fn mid_like(intrinsic: Intrinsic, args: &[Value], by_bytes: bool) -> VmResult<Value> {
    require_arity_range(intrinsic, args, 2, 3)?;
    let start = as_long(args[1].clone())?.saturating_sub(1).max(0) as usize;
    let length = if args.len() == 3 {
        Some(as_long(args[2].clone())?.max(0) as usize)
    } else {
        None
    };

    if by_bytes {
        if let Some(text) = value_as_str(&args[0]) {
            let byte_start = (start / 2).min(text.len());
            let byte_len = length.map(|l| l / 2).unwrap_or(text.len());
            let byte_end = byte_start.saturating_add(byte_len).min(text.len());
            if text.is_char_boundary(byte_start) && text.is_char_boundary(byte_end) {
                return Ok(Value::String(text[byte_start..byte_end].to_string().into()));
            }
        }
    }

    let text = if let Some(s) = value_as_str(&args[0]) {
        s.to_string()
    } else {
        as_string(args[0].clone())?
    };

    let value = if by_bytes {
        let bytes = to_utf16le_bytes(&text);
        let start = start.min(bytes.len());
        let end = length
            .map(|length| start.saturating_add(length).min(bytes.len()))
            .unwrap_or(bytes.len());
        from_utf16le_bytes(&bytes[start..end])
    } else {
        let chars = text.chars().collect::<Vec<_>>();
        let start = start.min(chars.len());
        let end = length
            .map(|length| start.saturating_add(length).min(chars.len()))
            .unwrap_or(chars.len());
        chars[start..end].iter().collect()
    };

    Ok(Value::String(value.into()))
}

fn value_as_str(value: &Value) -> Option<&str> {
    match value {
        Value::String(s) => Some(s),
        Value::Variant(VariantValue::String(s)) => Some(s),
        _ => None,
    }
}

fn instr(args: &[Value]) -> VmResult<Value> {
    if !(2..=4).contains(&args.len()) {
        return Err(VmError::runtime("InStr expects between 2 and 4 arguments"));
    }
    let text_compare = args.len() == 4 && is_text_compare(&args[3])?;

    let (start, text_idx, needle_idx) = if args.len() >= 3 {
        (
            as_long(args[0].clone())?.saturating_sub(1).max(0) as usize,
            1,
            2,
        )
    } else {
        (0usize, 0, 1)
    };

    if !text_compare {
        if let (Some(text), Some(needle)) = (
            value_as_str(&args[text_idx]),
            value_as_str(&args[needle_idx]),
        ) {
            if needle.is_empty() {
                return Ok(Value::Long((start + 1) as i64));
            }
            let byte_start = start.min(text.len());
            if text.is_char_boundary(byte_start) {
                let position = text[byte_start..]
                    .find(needle)
                    .map(|offset| (start + offset + 1) as i64)
                    .unwrap_or(0);
                return Ok(Value::Long(position));
            }
        }
    }

    let text = as_string(args[text_idx].clone())?;
    let needle = as_string(args[needle_idx].clone())?;
    let haystack = if text_compare {
        text.to_ascii_lowercase()
    } else {
        text
    };
    let needle = if text_compare {
        needle.to_ascii_lowercase()
    } else {
        needle
    };
    if needle.is_empty() {
        return Ok(Value::Long((start + 1) as i64));
    }
    let chars = haystack.chars().collect::<Vec<_>>();
    let prefix: String = chars.iter().take(start).collect();
    let byte_start = prefix.len();
    let position = haystack[byte_start..]
        .find(&needle)
        .map(|offset| haystack[..byte_start + offset].chars().count() as i64 + 1)
        .unwrap_or(0);
    Ok(Value::Long(position))
}

fn instr_b(args: &[Value]) -> VmResult<Value> {
    if !(2..=4).contains(&args.len()) {
        return Err(VmError::runtime("InStrB expects between 2 and 4 arguments"));
    }
    let (start, text, needle) = if args.len() >= 3 {
        (
            as_long(args[0].clone())?.saturating_sub(1).max(0) as usize,
            as_string(args[1].clone())?,
            as_string(args[2].clone())?,
        )
    } else {
        (
            0usize,
            as_string(args[0].clone())?,
            as_string(args[1].clone())?,
        )
    };
    let position = text.as_bytes()[start.min(text.len())..]
        .windows(needle.len())
        .position(|window| window == needle.as_bytes())
        .map(|offset| (start + offset + 1) as i64)
        .unwrap_or(0);
    Ok(Value::Long(position))
}

fn instr_rev(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::InStrRev, args, 2, 3)?;
    let text = as_string(args[0].clone())?;
    let needle = as_string(args[1].clone())?;
    let start = if args.len() == 3 {
        as_long(args[2].clone())?.max(0) as usize
    } else {
        text.chars().count()
    };
    let prefix = text.chars().take(start).collect::<String>();
    let position = prefix
        .rfind(&needle)
        .map(|offset| prefix[..offset].chars().count() as i64 + 1)
        .unwrap_or(0);
    Ok(Value::Long(position))
}

fn replace(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Replace, args, 3, 6)?;
    let expression = as_string(args[0].clone())?;
    let find = as_string(args[1].clone())?;
    let replacement = as_string(args[2].clone())?;
    let start = if args.len() >= 4 {
        as_long(args[3].clone())?.saturating_sub(1).max(0) as usize
    } else {
        0
    };
    let count = if args.len() >= 5 {
        let count = as_long(args[4].clone())?;
        if count < 0 {
            None
        } else {
            Some(count as usize)
        }
    } else {
        None
    };
    let text_compare = args.len() == 6 && is_text_compare(&args[5])?;

    if find.is_empty() {
        return Ok(Value::String(expression.into()));
    }

    let prefix = expression.chars().take(start).collect::<String>();
    let suffix = expression.chars().skip(start).collect::<String>();
    let replaced = if text_compare {
        replace_case_insensitive(&suffix, &find, &replacement, count)
    } else {
        if let Some(count) = count {
            suffix.replacen(&find, &replacement, count)
        } else {
            suffix.replace(&find, &replacement)
        }
    };
    Ok(Value::String(format!("{prefix}{replaced}").into()))
}

fn split(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Split, args, 1, 4)?;
    let expression = as_string(args[0].clone())?;
    let delimiter = if args.len() == 2 {
        as_string(args[1].clone())?
    } else if args.len() >= 2 {
        as_string(args[1].clone())?
    } else {
        " ".to_string()
    };
    let limit = if args.len() >= 3 {
        Some(as_long(args[2].clone())?)
    } else {
        None
    };
    let text_compare = args.len() == 4 && is_text_compare(&args[3])?;
    let values = if delimiter.is_empty() {
        expression
            .chars()
            .map(|ch| Value::String(ch.to_string().into()))
            .collect()
    } else {
        split_string(&expression, &delimiter, limit, text_compare)?
            .into_iter()
            .map(|part| Value::String(part.to_string().into()))
            .collect()
    };
    Ok(build_array(TypeSymbol::String, values))
}

fn join(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Join, args, 1, 2)?;
    let array = as_array(args[0].clone())?;
    let delimiter = if args.len() == 2 {
        as_string(args[1].clone())?
    } else {
        " ".to_string()
    };
    let values = array
        .borrow()
        .values()
        .into_iter()
        .map(as_string)
        .collect::<VmResult<Vec<_>>>()?;
    Ok(Value::String(values.join(&delimiter).into()))
}

fn array_fn(args: Vec<Value>) -> VmResult<Value> {
    Ok(build_array(TypeSymbol::Variant, args))
}

fn filter(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Filter, args, 2, 4)?;
    let array = as_array(args[0].clone())?;
    let needle = as_string(args[1].clone())?;
    let include = if args.len() == 3 {
        as_bool(args[2].clone())?
    } else if args.len() >= 3 {
        as_bool(args[2].clone())?
    } else {
        true
    };
    let text_compare = args.len() == 4 && is_text_compare(&args[3])?;
    let values = array
        .borrow()
        .values()
        .into_iter()
        .filter_map(|value| {
            let string = as_string(value.clone()).ok()?;
            let contains = if text_compare {
                string
                    .to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase())
            } else {
                string.contains(&needle)
            };
            if contains == include {
                Some(Value::String(string.into()))
            } else {
                None
            }
        })
        .collect();
    Ok(build_array(TypeSymbol::String, values))
}

fn str_fn(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::Str, args, 1)?;
    let value = as_double(args[0].clone())?;
    let prefix = if value >= 0.0 { " " } else { "" };
    Ok(Value::String(format!("{prefix}{value}").into()))
}

fn str_comp(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::StrComp, args, 2, 3)?;
    let left = as_string(args[0].clone())?;
    let right = as_string(args[1].clone())?;
    let compare_text = if args.len() == 3 && as_long(args[2].clone())? != 0 {
        (left.to_ascii_lowercase(), right.to_ascii_lowercase())
    } else {
        (left, right)
    };
    let ordering = compare_text.0.cmp(&compare_text.1);
    let value = match ordering {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    };
    Ok(Value::Long(value))
}

fn str_conv(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::StrConv, args, 2, 3)?;
    let text = as_string(args[0].clone())?;
    let flags = as_long(args[1].clone())?;
    let _lcid = if args.len() == 3 {
        Some(as_long(args[2].clone())?)
    } else {
        None
    };

    if flags & (4 | 8 | 16 | 32) != 0 {
        return Err(VmError::runtime(
            "StrConv wide/narrow and kana conversions are not supported yet",
        ));
    }

    let case_mode = flags & 3;
    let converted = if case_mode == 3 {
        to_proper_case(&text)
    } else if case_mode == 1 {
        text.to_uppercase()
    } else if case_mode == 2 {
        text.to_lowercase()
    } else {
        text
    };

    let _unicode_flags = flags & (64 | 128);
    Ok(Value::String(converted.into()))
}

fn string_fn(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::StringFn, args, 2)?;
    let count = as_long(args[0].clone())?.max(0) as usize;
    let ch = as_string(args[1].clone())?
        .chars()
        .next()
        .ok_or_else(|| VmError::runtime("String expects a non-empty character argument"))?;
    Ok(Value::String(ch.to_string().repeat(count).into()))
}

fn bound(args: &[Value], lower: bool) -> VmResult<Value> {
    if !(1..=2).contains(&args.len()) {
        return Err(VmError::runtime(if lower {
            "LBound expects 1 or 2 arguments"
        } else {
            "UBound expects 1 or 2 arguments"
        }));
    }
    let array = as_array(args[0].clone())?;
    let dimension = if args.len() == 2 {
        let dimension = as_long(args[1].clone())?;
        if dimension < 1 {
            return Err(VmError::runtime("array dimension must be >= 1"));
        }
        (dimension - 1) as usize
    } else {
        0
    };
    let bound = if lower {
        array.borrow().lbound(dimension)?
    } else {
        array.borrow().ubound(dimension)?
    };
    Ok(Value::Long(i64::from(bound)))
}

fn collection_count(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::CollectionCount, args, 1)?;
    let object = as_object(args[0].clone())?;
    let count = object.borrow().collection()?.count();
    Ok(Value::Long(count))
}

fn collection_item(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::CollectionItem, args, 2)?;
    let object = as_object(args[0].clone())?;
    object.borrow().collection()?.item(&args[1])
}

fn collection_remove(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::CollectionRemove, args, 2)?;
    let object = as_object(args[0].clone())?;
    object.borrow_mut().collection_mut()?.remove(&args[1])?;
    Ok(Value::Void)
}

fn collection_add(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::CollectionAdd, args, 2, 5)?;
    let object = as_object(args[0].clone())?;
    let value = args[1].clone();
    let key = if args.len() >= 3 {
        optional_collection_key(&args[2])?
    } else {
        None
    };
    let before = if args.len() >= 4 {
        optional_collection_selector_arg(&args[3])
    } else {
        None
    };
    let after = if args.len() >= 5 {
        optional_collection_selector_arg(&args[4])
    } else {
        None
    };
    object
        .borrow_mut()
        .collection_mut()?
        .add(value, key, before, after)?;
    Ok(Value::Void)
}

fn iif(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::IIf, args, 3)?;
    if as_bool(args[0].clone())? {
        Ok(Value::Variant(args[1].clone().into_variant()))
    } else {
        Ok(Value::Variant(args[2].clone().into_variant()))
    }
}

fn switch(args: &[Value]) -> VmResult<Value> {
    if args.is_empty() || args.len() % 2 != 0 {
        return Err(VmError::runtime(
            "Switch expects one or more expression/value pairs",
        ));
    }
    for pair in args.chunks_exact(2) {
        if as_bool(pair[0].clone())? {
            return Ok(Value::Variant(pair[1].clone().into_variant()));
        }
    }
    Ok(Value::Variant(VariantValue::Null))
}

fn open_file(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Open, args, 3, 4)?;
    let path = as_string(args[0].clone())?;
    let mode = as_string(args[1].clone())?;
    let number = as_long(args[2].clone())? as i32;
    let record_len = if args.len() == 4 {
        Some(as_long(args[3].clone())?.max(0) as usize)
    } else {
        None
    };
    files.open(path, &mode, number, record_len)?;
    Ok(Value::Void)
}

fn close_file(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Close, args, 0, 1)?;
    let number = if args.is_empty() {
        None
    } else {
        Some(as_long(args[0].clone())? as i32)
    };
    files.close(number)?;
    Ok(Value::Void)
}

fn kill_file(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::Kill, args, 1)?;
    let path = as_string(args[0].clone())?;
    fs::remove_file(std::path::Path::new(&path))
        .map_err(|error| VmError::runtime(format!("Kill failed: {error}")))?;
    Ok(Value::Void)
}

fn print_file(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Print, args, 1, usize::MAX)?;
    let number = as_long(args[0].clone())? as i32;
    let line = args[1..]
        .iter()
        .cloned()
        .map(display_value)
        .collect::<VmResult<Vec<_>>>()?
        .join(" ");
    files.print(number, &line)?;
    Ok(Value::Void)
}

fn write_file(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Write, args, 1, usize::MAX)?;
    let number = as_long(args[0].clone())? as i32;
    let record = args[1..]
        .iter()
        .cloned()
        .map(write_value)
        .collect::<VmResult<Vec<_>>>()?
        .join(",");
    files.write(number, &record)?;
    Ok(Value::Void)
}

fn input(files: &mut FileSystemState, args: &[Value], by_bytes: bool) -> VmResult<Value> {
    let intrinsic = if by_bytes {
        Intrinsic::InputB
    } else {
        Intrinsic::Input
    };
    require_arity(intrinsic, args, 2)?;
    let count = as_long(args[0].clone())?.max(0) as usize;
    let number = as_long(args[1].clone())? as i32;
    let value = if by_bytes {
        files.input_bytes(number, count)?
    } else {
        files.input(number, count)?
    };
    Ok(Value::String(value.into()))
}

fn line_input(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::LineInput, args, 1)?;
    let number = as_long(args[0].clone())? as i32;
    Ok(Value::String(files.line_input(number)?.into()))
}

fn eof(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::EOF, args, 1)?;
    let number = as_long(args[0].clone())? as i32;
    Ok(Value::Boolean(files.eof(number)?))
}

fn lof(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::LOF, args, 1)?;
    let number = as_long(args[0].clone())? as i32;
    Ok(Value::Long(files.lof(number)?))
}

fn loc(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::Loc, args, 1)?;
    let number = as_long(args[0].clone())? as i32;
    Ok(Value::Long(files.loc(number)?))
}

fn seek(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Seek, args, 1, 2)?;
    let number = as_long(args[0].clone())? as i32;
    let position = if args.len() == 2 {
        Some(as_long(args[1].clone())?)
    } else {
        None
    };
    Ok(Value::Long(files.seek(number, position)?))
}

fn file_len(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::FileLen, args, 1)?;
    let path = as_string(args[0].clone())?;
    Ok(Value::Long(files.file_len(&path)?))
}

fn file_attr(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::FileAttr, args, 1, 2)?;
    let number = as_long(args[0].clone())? as i32;
    let return_type = if args.len() == 2 {
        as_long(args[1].clone())? as i32
    } else {
        1
    };
    Ok(Value::Long(files.file_attr(number, return_type)?))
}

fn file_date_time(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::FileDateTime, args, 1)?;
    let path = as_string(args[0].clone())?;
    Ok(Value::Date(files.file_date_time(&path)?))
}

fn get_attr(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::GetAttr, args, 1)?;
    let path = as_string(args[0].clone())?;
    Ok(Value::Long(files.get_attr(&path)?))
}

fn set_attr(files: &mut FileSystemState, args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::SetAttr, args, 2)?;
    let path = as_string(args[0].clone())?;
    let attrs = as_long(args[1].clone())?;
    files.set_attr(&path, attrs)?;
    Ok(Value::Void)
}

fn msg_box(args: &[Value], output: &mut Vec<String>) -> VmResult<Value> {
    require_arity_range(Intrinsic::MsgBox, args, 1, 4)?;
    let prompt = as_string(args[0].clone())?;
    let style = if args.len() >= 2 {
        as_long(args[1].clone())?
    } else {
        0
    };
    let title = if args.len() >= 3 {
        as_string(args[2].clone())?
    } else {
        String::new()
    };
    let (buttons, default_result) = msg_box_buttons(style);
    let _ = output;
    Ok(Value::Long(show_msg_box(
        &title,
        &prompt,
        buttons.as_slice(),
        default_result,
    )?))
}

fn input_box(args: &[Value], output: &mut Vec<String>) -> VmResult<Value> {
    require_arity_range(Intrinsic::InputBox, args, 1, 3)?;
    let prompt = as_string(args[0].clone())?;
    let title = if args.len() >= 2 {
        as_string(args[1].clone())?
    } else {
        String::new()
    };
    let default = if args.len() == 3 {
        as_string(args[2].clone())?
    } else {
        String::new()
    };
    let _ = output;
    Ok(Value::String(
        show_input_box(&title, &prompt, &default)?.into(),
    ))
}

fn msg_box_buttons(style: i64) -> (Vec<(i64, &'static str)>, i64) {
    match style & 0x7 {
        1 => (vec![(1, "OK"), (2, "Cancel")], 1),
        2 => (vec![(3, "Abort"), (4, "Retry"), (5, "Ignore")], 3),
        3 => (vec![(6, "Yes"), (7, "No"), (2, "Cancel")], 6),
        4 => (vec![(6, "Yes"), (7, "No")], 6),
        5 => (vec![(4, "Retry"), (2, "Cancel")], 4),
        _ => (vec![(1, "OK")], 1),
    }
}

fn environ(args: &[Value]) -> VmResult<Value> {
    require_arity(Intrinsic::Environ, args, 1)?;
    match args[0].clone() {
        Value::String(name) => Ok(Value::String(
            std::env::var(&*name).unwrap_or_default().into(),
        )),
        other => {
            let index = as_long(other)?.max(1) as usize - 1;
            let value = std::env::vars()
                .nth(index)
                .map(|(_, value)| value)
                .unwrap_or_default();
            Ok(Value::String(value.into()))
        }
    }
}

fn shell(args: &[Value]) -> VmResult<Value> {
    require_arity_range(Intrinsic::Shell, args, 1, 2)?;
    let command = as_string(args[0].clone())?;
    let child = if cfg!(windows) {
        Command::new("cmd").args(["/C", &command]).spawn()
    } else {
        Command::new("sh").args(["-c", &command]).spawn()
    }
    .map_err(|error| VmError::runtime(format!("failed to launch shell command: {error}")))?;
    Ok(Value::Long(child.id() as i64))
}

fn string_map(
    intrinsic: Intrinsic,
    args: &[Value],
    f: impl FnOnce(String) -> String,
) -> VmResult<Value> {
    require_arity(intrinsic, args, 1)?;
    Ok(Value::String(f(as_string(args[0].clone())?).into()))
}

fn build_array(element_type: TypeSymbol, values: Vec<Value>) -> Value {
    Value::Array(Rc::new(RefCell::new(ArrayValue::from_values(
        element_type,
        values,
    ))))
}

fn is_array_value(value: &Value) -> bool {
    matches!(
        value,
        Value::Array(_) | Value::Variant(VariantValue::Array(_))
    )
}

fn type_name(value: &Value) -> String {
    match value {
        Value::Void => "Empty".to_string(),
        Value::Integer(_) => "Integer".to_string(),
        Value::Long(_) => "Long".to_string(),
        Value::Single(_) => "Single".to_string(),
        Value::Double(_) => "Double".to_string(),
        Value::Date(_) => "Date".to_string(),
        Value::Currency(_) => "Currency".to_string(),
        Value::Decimal(_) => "Decimal".to_string(),
        Value::Boolean(_) => "Boolean".to_string(),
        Value::String(_) => "String".to_string(),
        Value::Array(array) => format!("{:?}()", array.borrow().element_type),
        Value::Object(Some(object)) => object.borrow().class_name.clone(),
        Value::Object(None) => "Nothing".to_string(),
        Value::Record(record) => record.borrow().type_name.clone(),
        Value::Variant(VariantValue::Empty) => "Empty".to_string(),
        Value::Variant(VariantValue::Null) => "Null".to_string(),
        Value::Variant(VariantValue::Error(_)) => "Error".to_string(),
        Value::Variant(variant) => type_name(&variant.clone().into_value()),
    }
}

fn var_type_code(value: &Value) -> i32 {
    match value {
        Value::Void => 0,
        Value::Integer(_) => 2,
        Value::Long(_) => 3,
        Value::Single(_) => 4,
        Value::Double(_) => 5,
        Value::Currency(_) => 6,
        Value::Date(_) => 7,
        Value::String(_) => 8,
        Value::Object(_) => 9,
        Value::Boolean(_) => 11,
        Value::Decimal(_) => 14,
        Value::Variant(VariantValue::Empty) => 0,
        Value::Variant(VariantValue::Null) => 1,
        Value::Variant(VariantValue::Integer(_)) => 2,
        Value::Variant(VariantValue::Long(_)) => 3,
        Value::Variant(VariantValue::Single(_)) => 4,
        Value::Variant(VariantValue::Double(_)) => 5,
        Value::Variant(VariantValue::Currency(_)) => 6,
        Value::Variant(VariantValue::Date(_)) => 7,
        Value::Variant(VariantValue::String(_)) => 8,
        Value::Variant(VariantValue::Object(_)) => 9,
        Value::Variant(VariantValue::Error(_)) => 10,
        Value::Variant(VariantValue::Boolean(_)) => 11,
        Value::Variant(VariantValue::Decimal(_)) => 14,
        Value::Variant(VariantValue::Record(_)) => 36,
        Value::Variant(VariantValue::Array(_)) => 8192,
        Value::Record(_) => 36,
        Value::Array(_) => 8192,
    }
}

fn val(text: &str) -> f64 {
    let trimmed = text.trim_start();
    let mut end = 0usize;
    let mut seen_digit = false;
    let mut seen_dot = false;

    for (index, ch) in trimmed.char_indices() {
        let valid = if index == 0 && (ch == '+' || ch == '-') {
            true
        } else if ch.is_ascii_digit() {
            seen_digit = true;
            true
        } else if ch == '.' && !seen_dot {
            seen_dot = true;
            true
        } else {
            false
        };

        if !valid {
            break;
        }
        end = index + ch.len_utf8();
    }

    if !seen_digit {
        0.0
    } else {
        trimmed[..end].parse::<f64>().unwrap_or(0.0)
    }
}

fn create_object(args: &[Value], automation_host: &dyn AutomationHost) -> VmResult<Value> {
    require_arity_range(Intrinsic::CreateObject, args, 1, 2)?;
    let prog_id = as_string(args[0].clone())?;
    let remote_server = if args.len() > 1 {
        Some(as_string(args[1].clone())?)
    } else {
        None
    };
    let object = automation_host
        .create_object(&prog_id, remote_server.as_deref())?
        .ok_or_else(|| VmError::runtime(format!("automation server `{prog_id}` is unavailable")))?;
    Ok(Value::Object(Some(object)))
}

fn get_object(args: &[Value], automation_host: &dyn AutomationHost) -> VmResult<Value> {
    require_arity_range(Intrinsic::GetObject, args, 1, 2)?;
    let (path_name, class_name) = if args.len() == 1 {
        (None, Some(as_string(args[0].clone())?))
    } else {
        (
            optional_string_arg(&args[0])?,
            optional_string_arg(&args[1])?,
        )
    };
    let object = automation_host
        .get_object(path_name.as_deref(), class_name.as_deref())?
        .ok_or_else(|| {
            let label = class_name
                .as_deref()
                .or(path_name.as_deref())
                .unwrap_or("automation object");
            VmError::runtime(format!("automation object `{label}` is unavailable"))
        })?;
    Ok(Value::Object(Some(object)))
}

fn as_bool(value: Value) -> VmResult<bool> {
    match convert_value(value, TypeSymbol::Boolean)? {
        Value::Boolean(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_long(value: Value) -> VmResult<i64> {
    match convert_value(value, TypeSymbol::Long)? {
        Value::Long(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_double(value: Value) -> VmResult<f64> {
    match convert_value(value, TypeSymbol::Double)? {
        Value::Double(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_date(value: Value) -> VmResult<f64> {
    match convert_value(value, TypeSymbol::Date)? {
        Value::Date(value) => Ok(value),
        _ => unreachable!(),
    }
}

fn as_string(value: Value) -> VmResult<String> {
    match convert_value(value, TypeSymbol::String)? {
        Value::String(value) => Ok(value.to_string()),
        _ => unreachable!(),
    }
}

fn optional_string_arg(value: &Value) -> VmResult<Option<String>> {
    match value {
        Value::Variant(VariantValue::Empty) | Value::Object(None) => Ok(None),
        Value::Variant(VariantValue::Null) => Err(VmError::runtime("invalid use of Null")),
        other => Ok(Some(as_string(other.clone())?)),
    }
}

fn as_array(value: Value) -> VmResult<Rc<RefCell<ArrayValue>>> {
    match value {
        Value::Array(array) => Ok(array),
        Value::Variant(VariantValue::Array(array)) => Ok(array),
        _ => Err(VmError::runtime("expected array value")),
    }
}

fn as_object(value: Value) -> VmResult<ObjectRef> {
    match value {
        Value::Object(Some(object)) => Ok(object),
        Value::Variant(VariantValue::Object(Some(object))) => Ok(object),
        Value::Object(None) | Value::Variant(VariantValue::Object(None)) => {
            Err(VmError::runtime("object variable is Nothing"))
        }
        _ => Err(VmError::runtime("expected object value")),
    }
}

fn optional_collection_key(value: &Value) -> VmResult<Option<String>> {
    match value {
        Value::Variant(VariantValue::Empty) | Value::Object(None) => Ok(None),
        Value::Variant(VariantValue::Null) => Err(VmError::runtime("invalid use of Null")),
        other => Ok(Some(as_string(other.clone())?)),
    }
}

fn optional_collection_selector_arg(value: &Value) -> Option<Value> {
    match value {
        Value::Variant(VariantValue::Empty) | Value::Object(None) => None,
        other => Some(other.clone()),
    }
}

fn display_value(value: Value) -> VmResult<String> {
    match convert_value(value, TypeSymbol::String)? {
        Value::String(text) => Ok(text.to_string()),
        _ => unreachable!(),
    }
}

fn optional_double(args: &[Value], index: usize) -> VmResult<Option<f64>> {
    if args.len() <= index {
        Ok(None)
    } else {
        Ok(Some(as_double(args[index].clone())?))
    }
}

fn optional_due(args: &[Value], index: usize) -> VmResult<Option<f64>> {
    if args.len() <= index {
        Ok(None)
    } else {
        let due = as_long(args[index].clone())?;
        if due != 0 && due != 1 {
            return Err(VmError::runtime("due/type must be 0 or 1"));
        }
        Ok(Some(due as f64))
    }
}

fn positive_double(value: Value, name: &str) -> VmResult<f64> {
    let value = as_double(value)?;
    if value <= 0.0 {
        return Err(VmError::runtime(format!("{name} must be > 0")));
    }
    Ok(value)
}

fn positive_period(value: Value) -> VmResult<usize> {
    let value = as_long(value)?;
    if value < 1 {
        return Err(VmError::runtime("period must be >= 1"));
    }
    Ok(value as usize)
}

fn financial_pmt(rate: f64, nper: f64, present: f64, future: f64, due: f64) -> VmResult<f64> {
    if nper.abs() < f64::EPSILON {
        return Err(VmError::runtime("nper must not be zero"));
    }
    Ok(if rate.abs() < f64::EPSILON {
        -(future + present) / nper
    } else {
        let growth = (1.0 + rate).powf(nper);
        -(future + present * growth) * rate / ((1.0 + rate * due) * (growth - 1.0))
    })
}

fn financial_fv(rate: f64, nper: f64, payment: f64, present: f64, due: f64) -> f64 {
    if rate.abs() < f64::EPSILON {
        -(present + payment * nper)
    } else {
        let growth = (1.0 + rate).powf(nper);
        -(present * growth + payment * (1.0 + rate * due) * (growth - 1.0) / rate)
    }
}

fn financial_pv(rate: f64, nper: f64, payment: f64, future: f64, due: f64) -> f64 {
    if rate.abs() < f64::EPSILON {
        -(future + payment * nper)
    } else {
        let growth = (1.0 + rate).powf(nper);
        -(future + payment * (1.0 + rate * due) * (growth - 1.0) / rate) / growth
    }
}

fn period_payment_split(
    rate: f64,
    period: usize,
    nper: usize,
    present: f64,
    future: f64,
    due: f64,
) -> VmResult<(f64, f64)> {
    if period > nper {
        return Err(VmError::runtime("period must be <= nper"));
    }
    let payment = financial_pmt(rate, nper as f64, present, future, due)?;
    if rate.abs() < f64::EPSILON {
        return Ok((payment, 0.0));
    }
    if due == 1.0 && period == 1 {
        return Ok((payment, 0.0));
    }

    let mut balance = present;
    for current in 1..period {
        if due == 0.0 {
            let interest = -(balance * rate);
            let principal = payment - interest;
            balance += principal;
        } else {
            balance += payment;
            let interest = -(balance * rate);
            balance += interest;
        }
        let _ = current;
    }

    let interest = -(balance * rate);
    let principal = payment - interest;
    Ok((principal, interest))
}

fn cashflows_from_value(value: &Value) -> VmResult<Vec<f64>> {
    match value {
        Value::Array(array) => array.borrow().values().into_iter().map(as_double).collect(),
        Value::Variant(VariantValue::Array(array)) => {
            array.borrow().values().into_iter().map(as_double).collect()
        }
        other => Ok(vec![as_double(other.clone())?]),
    }
}

fn cashflows_from_args(args: &[Value]) -> VmResult<Vec<f64>> {
    let mut values = Vec::new();
    for arg in args {
        values.extend(cashflows_from_value(arg)?);
    }
    Ok(values)
}

fn solve_rate(
    nper: f64,
    payment: f64,
    present: f64,
    future: f64,
    due: f64,
    guess: f64,
) -> VmResult<f64> {
    let objective = |rate: f64| {
        if rate.abs() < f64::EPSILON {
            future + present + payment * nper
        } else {
            let growth = (1.0 + rate).powf(nper);
            future + present * growth + payment * (1.0 + rate * due) * (growth - 1.0) / rate
        }
    };
    solve_newton(objective, guess)
}

fn solve_irr(values: &[f64], guess: f64) -> VmResult<f64> {
    if values.is_empty() {
        return Err(VmError::runtime("IRR requires at least one cashflow"));
    }
    let objective = |rate: f64| {
        values
            .iter()
            .enumerate()
            .map(|(index, cashflow)| cashflow / (1.0 + rate).powi(index as i32))
            .sum::<f64>()
    };
    solve_newton(objective, guess)
}

fn mirr_value(values: &[f64], finance_rate: f64, reinvest_rate: f64) -> VmResult<f64> {
    if values.len() < 2 {
        return Err(VmError::runtime("MIRR requires at least two cashflows"));
    }
    let mut pv_negatives = 0.0;
    let mut fv_positives = 0.0;
    for (index, cashflow) in values.iter().enumerate() {
        if *cashflow < 0.0 {
            pv_negatives += cashflow / (1.0 + finance_rate).powi(index as i32);
        } else if *cashflow > 0.0 {
            fv_positives += cashflow
                * (1.0 + reinvest_rate).powi((values.len().saturating_sub(index + 1)) as i32);
        }
    }
    if pv_negatives >= 0.0 || fv_positives <= 0.0 {
        return Err(VmError::runtime(
            "MIRR requires at least one positive and one negative cashflow",
        ));
    }
    Ok(((-fv_positives / pv_negatives).powf(1.0 / (values.len() as f64 - 1.0))) - 1.0)
}

fn solve_newton(objective: impl Fn(f64) -> f64, initial: f64) -> VmResult<f64> {
    let mut guess = if initial <= -1.0 { -0.9 } else { initial };
    for _ in 0..128 {
        let value = objective(guess);
        if value.abs() < 1e-10 {
            return Ok(guess);
        }
        let delta = 1e-6;
        let derivative = (objective(guess + delta) - value) / delta;
        if derivative.abs() < 1e-12 {
            break;
        }
        let next = guess - value / derivative;
        if !next.is_finite() || next <= -1.0 {
            break;
        }
        if (next - guess).abs() < 1e-10 {
            return Ok(next);
        }
        guess = next;
    }
    Err(VmError::runtime("financial solver did not converge"))
}

#[derive(Debug, Clone, Copy)]
struct NumericFormatSpec {
    decimals: usize,
    group_digits: bool,
    include_leading_digit: bool,
    use_parens_for_negative: bool,
    percent: bool,
}

fn format_value_with_pattern(value: Value, pattern: &str) -> VmResult<String> {
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        return display_value(value);
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "general number" => return display_value(value),
        "currency" => {
            return format_numeric_options(
                value,
                NumericFormatSpec {
                    decimals: 4,
                    group_digits: true,
                    include_leading_digit: true,
                    use_parens_for_negative: false,
                    percent: false,
                },
            );
        }
        "fixed" => {
            return format_numeric_options(
                value,
                NumericFormatSpec {
                    decimals: 2,
                    group_digits: false,
                    include_leading_digit: true,
                    use_parens_for_negative: false,
                    percent: false,
                },
            );
        }
        "standard" => {
            return format_numeric_options(
                value,
                NumericFormatSpec {
                    decimals: 2,
                    group_digits: true,
                    include_leading_digit: true,
                    use_parens_for_negative: false,
                    percent: false,
                },
            );
        }
        "percent" => {
            return format_numeric_options(
                value,
                NumericFormatSpec {
                    decimals: 2,
                    group_digits: true,
                    include_leading_digit: true,
                    use_parens_for_negative: false,
                    percent: true,
                },
            );
        }
        "yes/no" => return Ok(if as_bool(value)? { "Yes" } else { "No" }.to_string()),
        "true/false" => return Ok(if as_bool(value)? { "True" } else { "False" }.to_string()),
        "on/off" => return Ok(if as_bool(value)? { "On" } else { "Off" }.to_string()),
        "general date" => {
            return Ok(format_date_time(
                as_date(value)?,
                DateTimeFormat::GeneralDate,
            ));
        }
        "long date" => return Ok(format_date_time(as_date(value)?, DateTimeFormat::LongDate)),
        "short date" => return Ok(format_date_time(as_date(value)?, DateTimeFormat::ShortDate)),
        "long time" => return Ok(format_date_time(as_date(value)?, DateTimeFormat::LongTime)),
        "short time" => return Ok(format_date_time(as_date(value)?, DateTimeFormat::ShortTime)),
        _ => {}
    }

    if is_date_pattern(trimmed) {
        return format_custom_date(as_date(value)?, trimmed);
    }

    if is_numeric_pattern(trimmed) {
        return format_numeric_pattern(value, trimmed);
    }

    Ok(as_string(value)?)
}

fn format_numeric_pattern(value: Value, pattern: &str) -> VmResult<String> {
    let section = select_numeric_pattern_section(pattern, &value);
    let decimals = section
        .split_once('.')
        .map(|(_, fraction)| {
            fraction
                .chars()
                .take_while(|ch| matches!(ch, '0' | '#'))
                .count()
        })
        .unwrap_or(0);
    let group_digits = section.contains(',');
    let include_leading_digit = !section.starts_with('.');
    let use_parens_for_negative = section.contains('(') && section.contains(')');
    let percent = section.contains('%');
    format_numeric_options(
        value,
        NumericFormatSpec {
            decimals,
            group_digits,
            include_leading_digit,
            use_parens_for_negative,
            percent,
        },
    )
}

fn format_numeric_options(value: Value, spec: NumericFormatSpec) -> VmResult<String> {
    let mut numeric = match value.clone() {
        Value::Currency(raw) => currency_to_f64(raw),
        other => as_double(other)?,
    };
    if spec.percent {
        numeric *= 100.0;
    }

    let negative = numeric.is_sign_negative();
    let mut absolute = numeric.abs();
    if absolute == 0.0 {
        absolute = 0.0;
    }

    let mut rendered = if spec.group_digits {
        format_grouped_fixed(absolute, spec.decimals)
    } else {
        format!("{:.*}", spec.decimals, absolute)
    };

    if !spec.include_leading_digit && absolute < 1.0 && rendered.starts_with('0') {
        rendered.remove(0);
    }

    if spec.percent {
        rendered.push('%');
    }

    let has_nonzero_digit = rendered.chars().any(|ch| ch.is_ascii_digit() && ch != '0');
    if negative && has_nonzero_digit {
        if spec.use_parens_for_negative {
            rendered = format!("({rendered})");
        } else {
            rendered = format!("-{rendered}");
        }
    }

    Ok(rendered)
}

fn format_grouped_fixed(value: f64, decimals: usize) -> String {
    let fixed = format!("{:.*}", decimals, value);
    let (integer, fraction) = match fixed.split_once('.') {
        Some((left, right)) => (left.to_string(), Some(right.to_string())),
        None => (fixed, None),
    };
    let grouped = group_digits(&integer);
    match fraction {
        Some(fraction) => format!("{grouped}.{fraction}"),
        None => grouped,
    }
}

fn group_digits(integer: &str) -> String {
    let digits = integer.chars().collect::<Vec<_>>();
    let mut grouped = String::with_capacity(integer.len() + integer.len() / 3);
    for (index, ch) in digits.iter().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(*ch);
    }
    grouped
}

fn select_numeric_pattern_section<'a>(pattern: &'a str, value: &Value) -> &'a str {
    let sections = pattern.split(';').collect::<Vec<_>>();
    let negative = match value {
        Value::Currency(raw) => *raw < 0,
        _ => as_double(value.clone())
            .map(|numeric| numeric < 0.0)
            .unwrap_or(false),
    };
    if negative && sections.len() >= 2 {
        sections[1].trim()
    } else {
        sections[0].trim()
    }
}

fn is_numeric_pattern(pattern: &str) -> bool {
    pattern.chars().all(|ch| {
        matches!(
            ch,
            '0' | '#' | '.' | ',' | '%' | ';' | '(' | ')' | '-' | '+'
        )
    })
}

fn is_date_pattern(pattern: &str) -> bool {
    let lower = pattern.to_ascii_lowercase();
    lower.contains('y')
        || lower.contains("dd")
        || lower.contains("mm")
        || lower.contains("hh")
        || lower.contains("nn")
        || lower.contains("ss")
}

fn format_custom_date(serial: f64, pattern: &str) -> VmResult<String> {
    let whole_days = serial.floor() as i64;
    let (year_value, month_value, day_value) = serial_to_civil(whole_days);
    let hours = hour(serial);
    let minutes = minute(serial);
    let seconds = second(serial);

    let mut rendered = pattern.to_string();
    let replacements = [
        ("yyyy", format!("{year_value:04}")),
        ("yy", format!("{:02}", year_value.rem_euclid(100))),
        ("hh", format!("{hours:02}")),
        ("nn", format!("{minutes:02}")),
        ("ss", format!("{seconds:02}")),
        ("mm", format!("{month_value:02}")),
        ("dd", format!("{day_value:02}")),
        ("h", hours.to_string()),
        ("n", minutes.to_string()),
        ("s", seconds.to_string()),
        ("m", month_value.to_string()),
        ("d", day_value.to_string()),
        ("y", year_value.to_string()),
    ];

    for (token, value) in replacements {
        rendered = rendered.replace(token, &value);
    }
    Ok(rendered)
}

fn optional_decimal_digits(args: &[Value], index: usize) -> VmResult<Option<usize>> {
    if args.len() <= index {
        return Ok(None);
    }
    Ok(Some(as_long(args[index].clone())?.max(0) as usize))
}

fn optional_bool_setting(args: &[Value], index: usize) -> VmResult<Option<bool>> {
    if args.len() <= index {
        return Ok(None);
    }
    Ok(Some(as_long(args[index].clone())? != 0))
}

fn is_text_compare(value: &Value) -> VmResult<bool> {
    Ok(as_long(value.clone())? == 1)
}

fn replace_case_insensitive(
    text: &str,
    find: &str,
    replacement: &str,
    count: Option<usize>,
) -> String {
    let mut remaining = text.to_string();
    let mut replaced = String::new();
    let needle = find.to_ascii_lowercase();
    let mut replacements_left = count.unwrap_or(usize::MAX);

    while replacements_left > 0 {
        let lower_remaining = remaining.to_ascii_lowercase();
        let Some(byte_offset) = lower_remaining.find(&needle) else {
            break;
        };
        replaced.push_str(&remaining[..byte_offset]);
        replaced.push_str(replacement);
        remaining = remaining[byte_offset + find.len()..].to_string();
        replacements_left = replacements_left.saturating_sub(1);
    }

    replaced.push_str(&remaining);
    replaced
}

fn split_string(
    expression: &str,
    delimiter: &str,
    limit: Option<i64>,
    text_compare: bool,
) -> VmResult<Vec<String>> {
    let max_parts = limit.unwrap_or(-1);
    if max_parts == 0 {
        return Ok(Vec::new());
    }
    if !text_compare {
        let parts = if max_parts > 0 {
            expression
                .splitn(max_parts as usize, delimiter)
                .map(ToString::to_string)
                .collect()
        } else {
            expression
                .split(delimiter)
                .map(ToString::to_string)
                .collect()
        };
        return Ok(parts);
    }

    let mut parts = Vec::new();
    let mut remaining = expression.to_string();
    let needle = delimiter.to_ascii_lowercase();
    while max_parts < 0 || parts.len() + 1 < max_parts as usize {
        let lower_remaining = remaining.to_ascii_lowercase();
        let Some(byte_offset) = lower_remaining.find(&needle) else {
            break;
        };
        parts.push(remaining[..byte_offset].to_string());
        remaining = remaining[byte_offset + delimiter.len()..].to_string();
    }
    parts.push(remaining);
    Ok(parts)
}

fn to_proper_case(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut start_of_word = true;
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            if start_of_word {
                for upper in ch.to_uppercase() {
                    result.push(upper);
                }
                start_of_word = false;
            } else {
                for lower in ch.to_lowercase() {
                    result.push(lower);
                }
            }
        } else {
            start_of_word = true;
            result.push(ch);
        }
    }
    result
}

fn write_value(value: Value) -> VmResult<String> {
    match value {
        Value::String(text) => Ok(format!("\"{}\"", text.replace('"', "\"\""))),
        other => display_value(other),
    }
}
