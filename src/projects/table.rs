//! Comma-separated files, edited cell by cell.
//!
//! Cells that aren't touched are written back exactly as they were, including
//! their quotes, so an edit shows up as a small change in version control.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    rows: Vec<Vec<Cell>>,
    separator: char,
    line_ending: &'static str,
    ends_with_newline: bool,
    byte_order_mark: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Cell {
    text: String,
    quoted: bool,
}

const BYTE_ORDER_MARK: char = '\u{feff}';

impl Table {
    pub fn parse(text: &str) -> Self {
        let unmarked = text.strip_prefix(BYTE_ORDER_MARK);
        let body = unmarked.unwrap_or(text);
        let separator = find_separator(body);
        let mut table = Self {
            rows: Vec::new(),
            separator,
            line_ending: if body.contains("\r\n") { "\r\n" } else { "\n" },
            ends_with_newline: body.ends_with('\n'),
            byte_order_mark: unmarked.is_some(),
        };
        if body.is_empty() {
            return table;
        }

        let mut row = Vec::new();
        let mut cell = Cell::default();
        let mut in_quotes = false;
        let mut chars = body.chars().peekable();
        while let Some(c) = chars.next() {
            if in_quotes {
                match c {
                    '"' if chars.peek() == Some(&'"') => {
                        chars.next();
                        cell.text.push('"');
                    }
                    '"' => in_quotes = false,
                    _ => cell.text.push(c),
                }
            } else if c == '"' && cell.text.is_empty() && !cell.quoted {
                cell.quoted = true;
                in_quotes = true;
            } else if c == separator {
                row.push(std::mem::take(&mut cell));
            } else if c == '\n' || (c == '\r' && chars.peek() == Some(&'\n')) {
                if c == '\r' {
                    chars.next();
                }
                row.push(std::mem::take(&mut cell));
                table.rows.push(std::mem::take(&mut row));
            } else {
                cell.text.push(c);
            }
        }
        if !table.ends_with_newline || in_quotes {
            row.push(cell);
            table.rows.push(row);
        }
        table
    }

    pub fn to_text(&self) -> String {
        let mut text = String::new();
        if self.byte_order_mark {
            text.push(BYTE_ORDER_MARK);
        }
        for (index, row) in self.rows.iter().enumerate() {
            if index > 0 {
                text.push_str(self.line_ending);
            }
            for (column, cell) in row.iter().enumerate() {
                if column > 0 {
                    text.push(self.separator);
                }
                self.write_cell(cell, &mut text);
            }
        }
        if self.ends_with_newline && !self.rows.is_empty() {
            text.push_str(self.line_ending);
        }
        text
    }

    fn write_cell(&self, cell: &Cell, text: &mut String) {
        let needs_quotes =
            cell.text.starts_with('"') || cell.text.contains([self.separator, '\n', '\r']);
        if cell.quoted || needs_quotes {
            text.push('"');
            text.push_str(&cell.text.replace('"', "\"\""));
            text.push('"');
        } else {
            text.push_str(&cell.text);
        }
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// The length of the longest row. Rows can differ in a hand-written file.
    pub fn column_count(&self) -> usize {
        self.rows.iter().map(Vec::len).max().unwrap_or(0)
    }

    pub fn cell(&self, row: usize, column: usize) -> &str {
        self.rows
            .get(row)
            .and_then(|cells| cells.get(column))
            .map_or("", |cell| &cell.text)
    }

    /// Changes a cell, and lengthens its row if it ends before that column.
    pub fn set_cell(&mut self, row: usize, column: usize, text: String) {
        let quoted = self.quotes_everything();
        let cells = &mut self.rows[row];
        while cells.len() <= column {
            cells.push(Cell {
                text: String::new(),
                quoted,
            });
        }
        // A stray quote in the middle is readable, but not every program accepts it.
        cells[column].quoted |= text.contains('"');
        cells[column].text = text;
    }

    pub fn insert_row(&mut self, at: usize) {
        let quoted = self.quotes_everything();
        let cell = Cell {
            text: String::new(),
            quoted,
        };
        let row = vec![cell; self.column_count().max(1)];
        self.rows.insert(at, row);
    }

    pub fn delete_row(&mut self, row: usize) {
        self.rows.remove(row);
    }

    pub fn insert_column(&mut self, at: usize) {
        let quoted = self.quotes_everything();
        if self.rows.is_empty() {
            self.insert_row(0);
            return;
        }
        let width = self.column_count();
        for row in &mut self.rows {
            // A column at the very end reaches every row; one in the middle
            // changes nothing in rows that stop before it.
            if at == width {
                row.resize(
                    width,
                    Cell {
                        text: String::new(),
                        quoted,
                    },
                );
            }
            if at <= row.len() {
                row.insert(
                    at,
                    Cell {
                        text: String::new(),
                        quoted,
                    },
                );
            }
        }
    }

    pub fn delete_column(&mut self, column: usize) {
        for row in &mut self.rows {
            if column < row.len() {
                row.remove(column);
            }
        }
        self.rows.retain(|row| !row.is_empty());
    }

    /// Whether new cells should have quotes to match the rest, as in KiCad's BOMs.
    fn quotes_everything(&self) -> bool {
        let mut cells = self.rows.iter().flatten().peekable();
        cells.peek().is_some() && cells.all(|cell| cell.quoted)
    }
}

/// Picks the separator that the first line uses most, ignoring quoted text.
fn find_separator(text: &str) -> char {
    let mut in_quotes = false;
    let mut counts = [(',', 0), (';', 0), ('\t', 0)];
    for c in text.chars() {
        match c {
            '"' => in_quotes = !in_quotes,
            '\n' if !in_quotes => break,
            _ if !in_quotes => {
                if let Some((_, count)) = counts.iter_mut().find(|(s, _)| *s == c) {
                    *count += 1;
                }
            }
            _ => {}
        }
    }
    let mut best = counts[0];
    for candidate in counts {
        if candidate.1 > best.1 {
            best = candidate;
        }
    }
    best.0
}

/// A column's letter, as in a spreadsheet: A to Z, then AA.
pub fn column_letter(mut column: usize) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push(char::from(b'A' + (column % 26) as u8));
        if column < 26 {
            break;
        }
        column = column / 26 - 1;
    }
    letters.iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_files_stay_the_same() {
        for text in [
            "",
            "\n",
            "a",
            "a,b\n1,2\n",
            "a,b\r\n1,2\r\n",
            "a;b\n\"1;5\";2",
            "\"Ref\",\"Value\"\n\"R1\",\"4k7\"\n",
            "Source:,fuzz.kicad_sch\n\nRef,Qty,Value\nR1,1,4k7\n",
            "a\tb\n1\t2\n",
            "\u{feff}a,b\n",
            "a,\"say \"\"hi\"\"\",c\n",
            "a,\"two\nlines\",c\n,,\n",
            "5\" pipe,x\n",
        ] {
            assert_eq!(Table::parse(text).to_text(), text, "{text:?}");
        }
    }

    #[test]
    fn reads_quotes_and_separators() {
        let table = Table::parse("Ref,Note\nR1,\"1%, 0.25 W\"\nR2,\"\"\"x\"\"\"\n");
        assert_eq!((table.row_count(), table.column_count()), (3, 2));
        assert_eq!(table.cell(1, 1), "1%, 0.25 W");
        assert_eq!(table.cell(2, 1), "\"x\"");
        assert_eq!(table.cell(9, 9), "");
        assert_eq!(Table::parse("a;b;c,d\n1;2;3\n").cell(1, 2), "3");
    }

    #[test]
    fn an_edit_changes_only_its_cell() {
        let mut table = Table::parse("a,b\n1,\"2\"\n3\n");
        table.set_cell(1, 0, "x,y".into());
        table.set_cell(2, 1, "4".into());
        assert_eq!(table.to_text(), "a,b\n\"x,y\",\"2\"\n3,4\n");
    }

    #[test]
    fn new_cells_match_a_quoted_file() {
        let mut table = Table::parse("\"a\",\"b\"\n");
        table.insert_row(1);
        table.set_cell(1, 0, "1".into());
        assert_eq!(table.to_text(), "\"a\",\"b\"\n\"1\",\"\"\n");
    }

    #[test]
    fn adds_and_deletes_rows_and_columns() {
        let mut table = Table::parse("a,b\n1,2\n3\n");
        table.insert_column(1);
        assert_eq!(table.to_text(), "a,,b\n1,,2\n3,\n");
        table.delete_column(1);
        assert_eq!(table.to_text(), "a,b\n1,2\n3\n");
        table.insert_column(2);
        assert_eq!(table.to_text(), "a,b,\n1,2,\n3,,\n");
        table.delete_row(0);
        assert_eq!(table.to_text(), "1,2,\n3,,\n");
    }

    #[test]
    fn starts_from_an_empty_file() {
        let mut table = Table::parse("");
        assert_eq!(table.row_count(), 0);
        table.insert_column(0);
        table.set_cell(0, 0, "Ref".into());
        assert_eq!(table.to_text(), "Ref");
    }

    #[test]
    fn names_columns_like_a_spreadsheet() {
        let names = [0, 25, 26, 51, 52, 701, 702].map(column_letter);
        assert_eq!(names, ["A", "Z", "AA", "AZ", "BA", "ZZ", "AAA"]);
    }
}
