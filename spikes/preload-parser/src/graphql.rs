//! Port of henia-go `internal/preload/graphql.go`.

pub fn mutation(document: &str) -> Result<bool, String> {
    let bytes = document.as_bytes();
    let (mut braces, mut parens) = (0_i32, 0_i32);
    let (mut expect_definition, mut definitions) = (true, 0);
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            b' ' | b'\t' | b'\n' | b'\r' | b',' => i += 1,
            b'#' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'"' => i = string(bytes, i)?,
            b'{' => {
                if braces == 0 && parens == 0 && expect_definition {
                    expect_definition = false;
                    definitions += 1;
                }
                braces += 1;
                i += 1;
            }
            b'}' => {
                braces -= 1;
                if braces < 0 {
                    return Err("unbalanced braces".into());
                }
                if braces == 0 && parens == 0 {
                    expect_definition = true;
                }
                i += 1;
            }
            b'(' => {
                parens += 1;
                i += 1;
            }
            b')' => {
                parens -= 1;
                if parens < 0 {
                    return Err("unbalanced parentheses".into());
                }
                i += 1;
            }
            b'_' | b'a'..=b'z' | b'A'..=b'Z' => {
                let start = i;
                while i < bytes.len() && (bytes[i] == b'_' || bytes[i].is_ascii_alphanumeric()) {
                    i += 1;
                }
                if braces == 0 && parens == 0 && expect_definition {
                    match &document[start..i] {
                        "mutation" => return Ok(true),
                        "query" | "subscription" | "fragment" => {
                            expect_definition = false;
                            definitions += 1;
                        }
                        name => return Err(format!("unexpected {name:?} at the top level")),
                    }
                }
            }
            _ => i += 1,
        }
    }
    if braces != 0 || parens != 0 {
        return Err("unbalanced document".into());
    }
    if definitions == 0 {
        return Err("empty document".into());
    }
    Ok(false)
}

fn string(bytes: &[u8], start: usize) -> Result<usize, String> {
    if bytes.len() >= start + 3 && &bytes[start..start + 3] == b"\"\"\"" {
        let mut i = start + 3;
        while i + 3 <= bytes.len() {
            if bytes[i] == b'\\' && i + 4 <= bytes.len() && &bytes[i + 1..i + 4] == b"\"\"\"" {
                i += 4;
                continue;
            }
            if &bytes[i..i + 3] == b"\"\"\"" {
                return Ok(i + 3);
            }
            i += 1;
        }
        return Err("unterminated block string".into());
    }
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'"' => return Ok(i + 1),
            b'\n' => return Err("unterminated string".into()),
            _ => {}
        }
        i += 1;
    }
    Err("unterminated string".into())
}
