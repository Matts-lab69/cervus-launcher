const REDACTED: &str = "[REDACTED]";

pub(super) fn redact(input: &str, profile: Option<&str>, secrets: &[String]) -> String {
    redact_multiline(input, profile, secrets)
        .replace('\r', "\\r")
        .replace('\n', "\\n")
}

pub(super) fn redact_multiline(input: &str, profile: Option<&str>, secrets: &[String]) -> String {
    let mut output = input.to_owned();
    let mut secrets: Vec<&str> = secrets
        .iter()
        .map(String::as_str)
        .filter(|secret| !secret.is_empty())
        .collect();
    secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    for secret in secrets {
        output = output.replace(secret, REDACTED);
    }

    if let Some(profile) = profile.filter(|profile| !profile.is_empty()) {
        output = redact_profile(&output, profile);
    }
    output = redact_generic_profile_paths(&output);

    output = redact_sensitive_values(&output);
    output
}

fn redact_profile(input: &str, profile: &str) -> String {
    let source = input.as_bytes();
    let target = profile.as_bytes();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0;
    let mut index = 0;

    while index < source.len() {
        if let Some(end) = profile_match_end(source, target, index) {
            result.push_str(&input[cursor..index]);
            result.push('~');
            index = end;
            cursor = index;
        } else {
            index += input[index..]
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(1);
        }
    }
    result.push_str(&input[cursor..]);
    result
}

fn profile_match_end(source: &[u8], target: &[u8], start: usize) -> Option<usize> {
    if !input_boundary(source, start) {
        return None;
    }
    let mut source_index = start;
    for byte in target {
        let actual = *source.get(source_index)?;
        if is_separator(*byte) {
            if !is_separator(actual) {
                return None;
            }
            source_index += 1;
            if actual == b'\\' && source.get(source_index) == Some(&b'\\') {
                source_index += 1;
            }
        } else {
            if !actual.eq_ignore_ascii_case(byte) {
                return None;
            }
            source_index += 1;
        }
    }
    input_boundary(source, source_index).then_some(source_index)
}

fn input_boundary(bytes: &[u8], index: usize) -> bool {
    index == bytes.len()
        || bytes
            .get(index)
            .is_some_and(|byte| byte & 0b1100_0000 != 0b1000_0000)
}

fn is_separator(byte: u8) -> bool {
    byte == b'/' || byte == b'\\'
}

fn redact_generic_profile_paths(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0;
    let mut index = 0;
    while index < bytes.len() {
        if !input_boundary(bytes, index) {
            index += 1;
            continue;
        }
        if let Some((user_start, windows_path)) = generic_profile_prefix(bytes, index) {
            let user_end = segment_end(bytes, user_start);
            if user_end > user_start {
                let visible_prefix_end = if windows_path { user_start } else { index };
                output.push_str(&input[cursor..visible_prefix_end]);
                output.push('~');
                cursor = user_end;
                index = user_end;
                continue;
            }
        }
        index += input[index..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
    }
    output.push_str(&input[cursor..]);
    output
}

fn generic_profile_prefix(bytes: &[u8], start: usize) -> Option<(usize, bool)> {
    if bytes
        .get(start..start + 6)
        .is_some_and(|part| part.eq_ignore_ascii_case(b"/home/"))
    {
        return Some((start + 6, false));
    }
    if bytes.get(start).is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(start + 1) == Some(&b':')
        && bytes.get(start + 2).is_some_and(|byte| is_separator(*byte))
    {
        let mut index = start + 3;
        if bytes.get(index) == Some(&b'\\') {
            index += 1;
        }
        if bytes
            .get(index..index + 5)
            .is_some_and(|part| part.eq_ignore_ascii_case(b"Users"))
        {
            let mut user_start = index + 5;
            if bytes
                .get(user_start)
                .is_some_and(|byte| is_separator(*byte))
            {
                user_start += 1;
                if bytes.get(user_start - 1) == Some(&b'\\')
                    && bytes.get(user_start) == Some(&b'\\')
                {
                    user_start += 1;
                }
                return Some((user_start, true));
            }
        }
    }
    None
}

fn segment_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < bytes.len()
        && !is_separator(bytes[end])
        && !matches!(bytes[end], b'"' | b'\'' | b'\n' | b'\r' | b'\t')
    {
        end += 1;
    }
    end
}

fn redact_sensitive_values(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0;
    let mut index = 0;

    while index < bytes.len() {
        if starts_bearer(bytes, index) {
            let value_start = index + 7;
            let (value_end, suffix_start) = value_bounds(bytes, value_start, false);
            if value_end > value_start {
                output.push_str(&input[cursor..value_start]);
                output.push_str(REDACTED);
                cursor = suffix_start;
                index = suffix_start;
                continue;
            }
        }
        let quoted_name = matches!(bytes[index], b'\'' | b'"')
            && bytes
                .get(index + 1)
                .is_some_and(|byte| !byte.is_ascii_whitespace());
        if (is_word_byte(bytes[index]) && (index == 0 || !is_word_byte(bytes[index - 1])))
            || quoted_name
        {
            let quote = quoted_name.then_some(bytes[index]);
            let start = index + usize::from(quoted_name);
            if quoted_name {
                index += 1;
                while index < bytes.len() && Some(bytes[index]) != quote {
                    if bytes[index] == b'\\' && index + 1 < bytes.len() {
                        index += 2;
                    } else {
                        index += 1;
                    }
                }
                if index == bytes.len() {
                    continue;
                }
            } else {
                while index < bytes.len() && is_word_byte(bytes[index]) {
                    index += 1;
                }
            }
            let name = &input[start..index];
            let sensitive = is_sensitive_name(name);
            let mut separator_end =
                index + usize::from(quoted_name && bytes.get(index) == quote.as_ref());
            while separator_end < bytes.len() && bytes[separator_end].is_ascii_whitespace() {
                separator_end += 1;
            }
            if quoted_name
                && !(sensitive
                    && separator_end < bytes.len()
                    && matches!(bytes[separator_end], b'=' | b':'))
            {
                index = start;
                continue;
            }
            if sensitive
                && separator_end < bytes.len()
                && matches!(bytes[separator_end], b'=' | b':')
            {
                let mut value_start = separator_end + 1;
                while value_start < bytes.len() && bytes[value_start].is_ascii_whitespace() {
                    value_start += 1;
                }
                let is_cookie = name.to_ascii_lowercase().contains("cookie");
                let (mut value_end, mut suffix_start) = value_bounds(bytes, value_start, is_cookie);
                if name.to_ascii_lowercase().contains("authorization") && value_end < bytes.len() {
                    let mut token_start = value_end;
                    while token_start < bytes.len() && bytes[token_start].is_ascii_whitespace() {
                        token_start += 1;
                    }
                    let (token_end, token_suffix) = value_bounds(bytes, token_start, false);
                    if token_end > token_start {
                        value_end = token_end;
                        suffix_start = token_suffix;
                    }
                }
                if value_end > value_start {
                    output.push_str(&input[cursor..value_start]);
                    if matches!(bytes.get(value_start), Some(b'\'' | b'"')) {
                        output.push(bytes[value_start] as char);
                    }
                    output.push_str(REDACTED);
                    if matches!(bytes.get(value_start), Some(b'\'' | b'"')) {
                        output.push(bytes[value_start] as char);
                    }
                    cursor = suffix_start;
                    index = suffix_start;
                    continue;
                }
            }
            continue;
        }

        index += input[index..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
    }
    output.push_str(&input[cursor..]);
    output
}

fn value_bounds(bytes: &[u8], start: usize, allow_spaces: bool) -> (usize, usize) {
    if start >= bytes.len() {
        return (start, start);
    }
    let quote = if matches!(bytes[start], b'\'' | b'"') {
        Some(bytes[start])
    } else {
        None
    };
    let value_start = start + usize::from(quote.is_some());
    let mut end = value_start;
    while end < bytes.len() {
        if quote == Some(bytes[end]) {
            return (end, end + 1);
        }
        if quote.is_some() && bytes[end] == b'\\' && end + 1 < bytes.len() {
            end += 2;
            continue;
        }
        if quote.is_none() {
            if bytes[end].is_ascii_whitespace()
                && (!allow_spaces || follows_sensitive_assignment(bytes, end))
            {
                break;
            }
            if matches!(bytes[end], b'&' | b',' | b')' | b']' | b'}')
                || (bytes[end] == b';' && !allow_spaces)
            {
                break;
            }
        }
        end += 1;
    }
    (end, end)
}

fn follows_sensitive_assignment(bytes: &[u8], whitespace: usize) -> bool {
    let mut start = whitespace;
    while start < bytes.len() && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    let mut end = start;
    while end < bytes.len() && is_word_byte(bytes[end]) {
        end += 1;
    }
    end > start
        && bytes.get(end) == Some(&b'=')
        && std::str::from_utf8(&bytes[start..end]).is_ok_and(is_sensitive_name)
}

fn starts_bearer(bytes: &[u8], index: usize) -> bool {
    bytes.get(index..index + 7).is_some_and(|part| {
        part[..6].eq_ignore_ascii_case(b"Bearer") && part[6].is_ascii_whitespace()
    })
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

fn is_sensitive_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "key",
        "token",
        "secret",
        "password",
        "authorization",
        "cookie",
    ]
    .iter()
    .any(|part| name.contains(part))
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn redacts_windows_profile_case_and_separator_variants() {
        let profile = format!(r"C:\{}\{}\AppData", "Users", "example");
        let sample = format!(
            r"C:/{}\{}\AppData\Local and c:\{}\{}\appdata",
            "Users", "example", "users", "example"
        );
        let result = redact(&format!("File {sample}"), Some(&profile), &[]);
        assert_eq!(result, "File ~\\Local and ~");
    }

    #[test]
    fn redacts_debug_escaped_windows_profile_and_forward_slashes() {
        let profile = format!(r"C:\{}\{}\AppData", "Users", "example");
        let escaped = format!(
            r#"path="C:\\{}\\{}\\AppData" other=C:/{}/{}/AppData"#,
            "Users", "example", "Users", "example"
        );
        let result = redact(&escaped, Some(&profile), &[]);
        assert_eq!(result, r#"path="~" other=~"#);
    }

    #[test]
    fn redacts_generic_personal_path_segments_and_keeps_suffixes() {
        let result = redact(
            r#"unix=/home/sample-user/project/file.rs windows="D:\\Users\\sample-user\\project\\file.rs" mixed=E:/Users/sample-user/project"#,
            None,
            &[],
        );
        assert_eq!(
            result,
            r#"unix=~/project/file.rs windows="D:\\Users\\~\\project\\file.rs" mixed=E:/Users/~/project"#
        );
        assert!(!result.contains("sample-user"));
    }

    #[test]
    fn redacts_unicode_profile_components_without_exposing_them() {
        let result = redact("trace /home/δοκιμή/src/main.rs", None, &[]);
        assert_eq!(result, "trace ~/src/main.rs");
        assert!(!result.contains("δοκιμή"));
    }

    #[test]
    fn redacts_secrets_longest_first_without_leaking_overlaps() {
        let result = redact(
            "values: dummy-token-long dummy-token",
            None,
            &["dummy-token".into(), "dummy-token-long".into()],
        );
        assert_eq!(result, "values: [REDACTED] [REDACTED]");
    }

    #[test]
    fn redacts_json_quoted_sensitive_names() {
        let result = redact(r#"{"api_key":"dummy-value","state":"ready"}"#, None, &[]);
        assert_eq!(result, r#"{"api_key":"[REDACTED]","state":"ready"}"#);
        assert!(!result.contains("dummy-value"));
    }

    #[test]
    fn redacts_quoted_sensitive_names_with_punctuation_spaces_and_single_quotes() {
        let result = redact(
            r#"{"api.key":"dummy-dot","api key":"dummy-space"} 'password'='dummy-pass'"#,
            None,
            &[],
        );
        assert_eq!(
            result,
            r#"{"api.key":"[REDACTED]","api key":"[REDACTED]"} 'password'='[REDACTED]'"#
        );
        assert!(!result.contains("dummy-"));
    }

    #[test]
    fn redacts_sensitive_assignment_inside_quoted_text() {
        let result = redact(
            r#"message="connection password=dummy-pass failed""#,
            None,
            &[],
        );
        assert_eq!(result, r#"message="connection password=[REDACTED] failed""#);
        assert!(!result.contains("dummy-pass"));
    }

    #[test]
    fn redacts_assignments_queries_and_bearer_headers() {
        let result = redact("GET /?key=dummy-key&mode=brief Authorization: Bearer dummy-token password='dummy-pass'", None, &[]);
        assert_eq!(
            result,
            "GET /?key=[REDACTED]&mode=brief Authorization: [REDACTED] password='[REDACTED]'"
        );
    }

    #[test]
    fn preserves_harmless_text_and_handles_unicode_and_lines() {
        let result = redact("ordinary café marker\nnext", None, &[]);
        assert_eq!(result, r"ordinary café marker\nnext");
    }

    #[test]
    fn sensitive_names_are_case_insensitive_and_empty_secrets_are_ignored() {
        let result = redact(
            "API_TOKEN = \"dummy-value\" status=ready",
            None,
            &[String::new()],
        );
        assert_eq!(result, "API_TOKEN = \"[REDACTED]\" status=ready");
        assert!(!result.contains("dummy-value"));
    }

    #[test]
    fn redacts_basic_authorization_cookie_and_escaped_quotes() {
        let result = redact(
            r#"Authorization: Basic dummy-credential Cookie: session id=dummy-cookie; theme=light password="dummy\"pass""#,
            None,
            &[],
        );
        assert_eq!(
            result,
            r#"Authorization: [REDACTED] Cookie: [REDACTED] password="[REDACTED]""#
        );
        assert!(!result.contains("dummy-credential"));
        assert!(!result.contains("dummy-cookie"));
        assert!(!result.contains("dummy\\\"pass"));
    }

    #[test]
    fn exact_secret_containing_profile_is_redacted_before_profile() {
        let profile = format!(r"C:\{}\{}", "Users", "example");
        let credential = format!(r"credential={}", profile);
        let result = redact(&credential, Some(&profile), std::slice::from_ref(&profile));
        assert_eq!(result, "credential=[REDACTED]");
    }
}
