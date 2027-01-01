//! Delimited text, a record at a time: what Oura's export is written in.
//!
//! [`Table::open`] reads the header and takes the delimiter from it (`;` or
//! `,`, whichever the header has more of); [`Table::next_row`] gives each
//! record after it. A field in double quotes may hold the delimiter, line
//! breaks and `""` for a quote; a quote inside an unquoted field is just a
//! character, so a bare JSON cell reads as it is. Nothing is kept but the
//! current record.

use std::collections::HashMap;
use std::io::{self, BufRead};

pub struct Table<R> {
    reader: R,
    delimiter: u8,
    columns: HashMap<String, usize>,
    line: Vec<u8>,
}

/// One record: its fields by the header's names.
pub struct Row<'a> {
    columns: &'a HashMap<String, usize>,
    fields: Vec<String>,
}

impl Row<'_> {
    /// The field under `column`, trimmed; `None` when absent or empty.
    pub fn get(&self, column: &str) -> Option<&str> {
        let field = self.fields.get(*self.columns.get(column)?)?.trim();
        (!field.is_empty()).then_some(field)
    }
}

impl<R: BufRead> Table<R> {
    /// Reads the header. `None` when there is none.
    pub fn open(mut reader: R) -> io::Result<Option<Table<R>>> {
        let mut line = Vec::new();
        // The header is one line: its names hold no line breaks.
        if reader.read_until(b'\n', &mut line)? == 0 {
            return Ok(None);
        }
        let header = line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&line);
        let count = |d: u8| header.iter().filter(|&&b| b == d).count();
        let delimiter = if count(b';') > count(b',') {
            b';'
        } else {
            b','
        };
        let mut fields = Vec::new();
        split(header, delimiter, &mut fields, &mut Vec::new(), &mut false);
        let columns = fields
            .into_iter()
            .enumerate()
            .map(|(i, name)| (name.trim().to_ascii_lowercase(), i))
            .collect();
        Ok(Some(Table {
            reader,
            delimiter,
            columns,
            line,
        }))
    }

    /// Whether the header names `column`.
    pub fn has(&self, column: &str) -> bool {
        self.columns.contains_key(column)
    }

    /// The next record that isn't a blank line; `None` at the end.
    pub fn next_row(&mut self) -> io::Result<Option<Row<'_>>> {
        loop {
            let (mut fields, mut field, mut quoted) = (Vec::new(), Vec::new(), false);
            let mut read = false;
            loop {
                self.line.clear();
                if self.reader.read_until(b'\n', &mut self.line)? == 0 {
                    break;
                }
                read = true;
                split(
                    &self.line,
                    self.delimiter,
                    &mut fields,
                    &mut field,
                    &mut quoted,
                );
                if !quoted {
                    break;
                }
            }
            if !read {
                return Ok(None);
            }
            if quoted {
                // The file ended inside a quoted field: keep what there is.
                fields.push(text(std::mem::take(&mut field)));
            }
            if fields.iter().any(|f| !f.trim().is_empty()) {
                return Ok(Some(Row {
                    columns: &self.columns,
                    fields,
                }));
            }
        }
    }
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Splits one line into `fields`. `field` and `quoted` carry a quoted field
/// that runs on to the next line; the record's last field is pushed when the
/// line ends outside quotes.
fn split(
    line: &[u8],
    delimiter: u8,
    fields: &mut Vec<String>,
    field: &mut Vec<u8>,
    quoted: &mut bool,
) {
    let mut i = 0;
    while i < line.len() {
        let b = line[i];
        if *quoted {
            if b != b'"' {
                field.push(b);
            } else if line.get(i + 1) == Some(&b'"') {
                field.push(b'"');
                i += 1;
            } else {
                *quoted = false;
            }
        } else if b == b'"' && field.is_empty() {
            *quoted = true;
        } else if b == delimiter {
            fields.push(text(std::mem::take(field)));
        } else if b != b'\n' && b != b'\r' {
            field.push(b);
        }
        i += 1;
    }
    if !*quoted {
        fields.push(text(std::mem::take(field)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str, columns: &[&str]) -> Vec<Vec<Option<String>>> {
        let mut table = Table::open(text.as_bytes()).unwrap().unwrap();
        let mut out = Vec::new();
        while let Some(row) = table.next_row().unwrap() {
            out.push(
                columns
                    .iter()
                    .map(|c| row.get(c).map(str::to_string))
                    .collect(),
            );
        }
        out
    }

    fn some(s: &str) -> Option<String> {
        Some(s.to_string())
    }

    #[test]
    fn the_delimiter_is_the_headers() {
        assert_eq!(
            rows("a;b\n1,5;2\n", &["a", "b"]),
            [[some("1,5"), some("2")]]
        );
        assert_eq!(
            rows("a,b\r\n1;5,2\r\n", &["a", "b"]),
            [[some("1;5"), some("2")]]
        );
    }

    #[test]
    fn quoted_fields_hold_delimiters_quotes_and_line_breaks() {
        let text = "id;cell;n\nx;\"{\"\"items\"\": [1; 2]}\";3\ny;\"two\nlines\";4\n";
        assert_eq!(
            rows(text, &["id", "cell", "n"]),
            [
                [some("x"), some("{\"items\": [1; 2]}"), some("3")],
                [some("y"), some("two\nlines"), some("4")],
            ]
        );
    }

    #[test]
    fn a_bare_json_cell_is_read_as_it_is() {
        assert_eq!(
            rows("id;cell\nx;{\"a\": [1, 2]}\n", &["cell"]),
            [[some("{\"a\": [1, 2]}")]]
        );
    }

    #[test]
    fn empty_fields_missing_columns_and_blank_lines() {
        let text = "\u{feff}A; b ;c\n\n1;;\n\n2\n";
        assert_eq!(
            rows(text, &["a", "b", "c", "d"]),
            [[some("1"), None, None, None], [some("2"), None, None, None]]
        );
    }

    #[test]
    fn nothing_and_a_header_alone() {
        assert!(Table::open(&b""[..]).unwrap().is_none());
        assert!(rows("a;b\n", &["a"]).is_empty());
        let table = Table::open(&b"a;b"[..]).unwrap().unwrap();
        assert!(table.has("b") && !table.has("c"));
    }

    #[test]
    fn a_file_cut_inside_a_quote_keeps_what_there_is() {
        assert_eq!(
            rows("a;b\n1;\"cut", &["a", "b"]),
            [[some("1"), some("cut")]]
        );
    }
}
