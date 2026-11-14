#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgumentsError {
    pub message: &'static str,
}

pub fn parse_arguments(input: &str) -> Result<Vec<String>, ArgumentsError> {
    let mut values = Vec::new();
    let mut current = String::new();
    let mut chars = input.chars().peekable();
    let mut quoted = false;
    let mut started = false;
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                let mut slashes = 1usize;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    slashes += 1;
                }
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.extend(std::iter::repeat_n('\\', slashes / 2));
                    if slashes.is_multiple_of(2) {
                        quoted = !quoted;
                    } else {
                        current.push('"');
                    }
                    started = true;
                } else {
                    current.extend(std::iter::repeat_n('\\', slashes));
                    started = true;
                }
            }
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    values.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            other => {
                current.push(other);
                started = true;
            }
        }
    }
    if quoted {
        return Err(ArgumentsError {
            message: "Hay comillas sin cerrar en los argumentos.",
        });
    }
    if started {
        values.push(current);
    }
    Ok(values)
}

pub fn format_arguments(values: &[String]) -> String {
    values
        .iter()
        .map(|value| {
            if !value.is_empty() && !value.chars().any(char::is_whitespace) && !value.contains('"')
            {
                return value.clone();
            }
            let mut out = String::from("\"");
            let mut slashes = 0usize;
            for ch in value.chars() {
                if ch == '\\' {
                    slashes += 1;
                    continue;
                }
                if ch == '"' {
                    out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                    out.push('"');
                    slashes = 0;
                    continue;
                }
                out.extend(std::iter::repeat_n('\\', slashes));
                slashes = 0;
                out.push(ch);
            }
            out.extend(std::iter::repeat_n('\\', slashes * 2));
            out.push('"');
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_spaces_empty_quotes_and_backslashes() {
        let values = vec![
            "two words".into(),
            String::new(),
            "C:\\Games\\A\\".into(),
            "say \"hi\"".into(),
        ];
        assert_eq!(parse_arguments(&format_arguments(&values)).unwrap(), values);
    }

    #[test]
    fn rejects_unmatched_quote_and_keeps_quoted_empty_argument() {
        assert_eq!(parse_arguments("\"\" x").unwrap(), vec!["", "x"]);
        assert!(parse_arguments("--name \"broken").is_err());
    }
}
