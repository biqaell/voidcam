//! Turns Lua errors into one sentence that names the file and line of the user's script.

/// The name of the prelude chunk; its lines are useless to users, so they are never shown.
pub const PRELUDE: &str = "[panggung]";

pub fn describe(e: &mlua::Error) -> String {
    let (message, trace) = unpack(e);
    locate(&message, &trace)
}

/// Only the message, without a location, for joining into another message.
pub fn message(e: &mlua::Error) -> String {
    unpack(e).0
}

fn unpack(e: &mlua::Error) -> (String, String) {
    use mlua::Error as M;
    let plain = |s: String| (s, String::new());
    match e {
        M::RuntimeError(s) => match s.split_once("\nstack traceback:") {
            Some((m, t)) => (m.trim_end().into(), t.into()),
            None => plain(s.clone()),
        },
        M::SyntaxError { message, .. } => plain(format!("Syntax error: {message}")),
        M::MemoryError(_) => plain(
            "Script memory is full. Reduce the number of objects or the size of tables".into(),
        ),
        M::CallbackError { traceback, cause } => {
            let (m, inner) = unpack(cause);
            (
                m,
                if inner.is_empty() {
                    traceback.clone()
                } else {
                    inner
                },
            )
        }
        M::BadArgument { pos, cause, .. } => {
            let (m, t) = unpack(cause);
            (format!("argument {pos}: {m}"), t)
        }
        M::FromLuaConversionError { from, to, .. } => {
            let to = match to.as_str() {
                "f32" | "f64" | "i32" | "i64" | "u32" | "usize" => "number",
                "String" | "&str" | "string" => "string",
                "bool" => "boolean",
                other => other,
            };
            plain(format!("needs {to}, got {from}"))
        }
        M::CoroutineUnresumable => plain("the coroutine has finished and cannot be resumed".into()),
        M::UserDataBorrowError | M::UserDataBorrowMutError => {
            plain("the same object is used twice in one call; use :Clone() for one of them".into())
        }
        M::ExternalError(e) => plain(e.to_string()),
        M::WithContext { cause, .. } => unpack(cause),
        other => plain(other.to_string()),
    }
}

/// `file:line` at the start of a traceback or message line.
fn place(line: &str) -> Option<(&str, &str, &str)> {
    line.match_indices(':').find_map(|(i, _)| {
        let rest = &line[i + 1..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let after = &rest[digits..];
        (digits > 0 && i > 0 && (after.is_empty() || after.starts_with([':', ' '])))
            .then(|| (&line[..i], &rest[..digits], after))
    })
}

/// Put a location in front of a message that does not have one yet.
pub fn locate(message: &str, trace: &str) -> String {
    let mut body = message;
    if let Some((source, _, after)) = place(message)
        && after.starts_with(": ")
    {
        if source != PRELUDE {
            return message.into();
        }
        body = &after[2..];
    }
    let user = trace
        .lines()
        .filter_map(|l| place(l.trim()))
        .find(|(source, ..)| *source != PRELUDE && *source != "[C]");
    match user {
        Some((source, line, _)) => format!("{source}:{line}: {body}"),
        None => body.into(),
    }
}
