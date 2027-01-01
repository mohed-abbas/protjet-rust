//! Reads `case.toml`: what each run starts from.
//!
//! The `toml` crate is not on the list of the README §3, and the cases only use a few
//! forms, one per line. So this reads those forms and refuses the rest, without ever
//! skipping a line it does not understand (journal D-005).

use vm::{MEMORY_CELLS, Memory};

use crate::CaseError;

/// The budget of a run that gives none.
const DEFAULT_BUDGET: u16 = 1000;

/// The content of `case.toml`.
#[derive(Debug, PartialEq, Eq)]
pub struct Input {
    /// The clause of the spec the case is about.
    pub clause: String,
    /// The fault the loader must raise, if the program must not load.
    pub load_error: Option<String>,
    /// One per `[[exec]]`.
    pub runs: Vec<Run>,
}

/// What a run starts from.
#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    pub budget: u16,
    pub mem: Memory,
}

impl Input {
    /// Reads the text of a `case.toml`.
    pub fn parse(text: &str) -> Result<Self, CaseError> {
        let mut input = Self {
            clause: String::new(),
            load_error: None,
            runs: Vec::new(),
        };
        // How many `[` of an `answers` spread over several lines are still open.
        let mut open = 0;
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if open > 0 {
                open += brackets(line);
                continue;
            }
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            input
                .read_line(line, &mut open)
                .map_err(|reason| CaseError::Input {
                    line: index + 1,
                    reason,
                })?;
        }
        Ok(input)
    }

    fn read_line(&mut self, line: &str, open: &mut i32) -> Result<(), &'static str> {
        if before_comment(line) == "[[exec]]" {
            self.runs.push(Run {
                budget: DEFAULT_BUDGET,
                mem: [0; MEMORY_CELLS],
            });
            return Ok(());
        }
        let (key, value) = line.split_once('=').ok_or("expected `key = value`")?;
        let run = self.runs.last_mut().ok_or("this belongs under `[[exec]]`");
        match key.trim() {
            "description" | "category" => {}
            "clause" => self.clause = string(value)?.to_string(),
            "load_error" => self.load_error = Some(string(value)?.to_string()),
            "budget" => {
                run?.budget = u16::try_from(integer(before_comment(value))?)
                    .ok()
                    .filter(|budget| *budget > 0)
                    .ok_or("the budget is not in 1..=65535")?;
            }
            "mem" => read_cells(before_comment(value), &mut run?.mem)?,
            // The same answers are in `expected.json`, next to their questions.
            "answers" => {
                run?;
                *open = brackets(value);
            }
            _ => return Err("unknown key"),
        }
        Ok(())
    }
}

/// Reads `{ 3 = 42, 7 = -1 }` into `mem`.
fn read_cells(table: &str, mem: &mut Memory) -> Result<(), &'static str> {
    let cells = table
        .strip_prefix('{')
        .and_then(|table| table.strip_suffix('}'))
        .ok_or("expected `{ cell = value }`")?;
    if cells.trim().is_empty() {
        return Ok(());
    }
    for pair in cells.split(',') {
        let (cell, value) = pair.split_once('=').ok_or("expected `cell = value`")?;
        let cell = usize::try_from(integer(cell)?)
            .ok()
            .and_then(|cell| mem.get_mut(cell))
            .ok_or("the cell is not in 0..=255")?;
        *cell = integer(value)?;
    }
    Ok(())
}

/// The text between the quotes. The strings read here are names, without escapes.
fn string(value: &str) -> Result<&str, &'static str> {
    let (text, rest) = value
        .trim()
        .strip_prefix('"')
        .and_then(|value| value.split_once('"'))
        .ok_or("expected a string in quotes")?;
    if text.contains('\\') || !before_comment(rest).is_empty() {
        return Err("expected a simple string");
    }
    Ok(text)
}

/// A decimal integer. TOML allows `_` between digits.
fn integer(text: &str) -> Result<i64, &'static str> {
    let digits = text.trim().replace('_', "");
    digits.parse().map_err(|_| "expected an integer")
}

/// `text` without the comment at its end. Only for text without strings.
fn before_comment(text: &str) -> &str {
    text.split('#').next().unwrap_or_default().trim()
}

/// How many more `[` than `]` there are before the comment.
fn brackets(text: &str) -> i32 {
    before_comment(text)
        .chars()
        .map(|c| match c {
            '[' => 1,
            ']' => -1,
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(text: &str) -> String {
        Input::parse(text).unwrap_err().to_string()
    }

    #[test]
    fn reads_the_forms_of_format_md() {
        let input = Input::parse(
            r#"
            # A comment.
            description = "a \"strange\" # title = [["
            category = "gas"
            clause = "B.2" # comment

            [[exec]]
            budget = 12      # from 1 to 65535
            mem = { 3 = 42, 255 = -9_223_372_036_854_775_808 }   # sparse
            answers = [{ sense = 0 }, { act = true }]

            [[exec]] # all by default
            answers = [
                { sense_fault = "BadSensor" }, # ]
                { rand = 7 },
            ]
            mem = {}
            "#,
        )
        .unwrap();
        let mut mem = [0; MEMORY_CELLS];
        (mem[3], mem[255]) = (42, i64::MIN);
        let runs = [(12, mem), (1000, [0; MEMORY_CELLS])];
        assert_eq!(input.clause, "B.2");
        assert_eq!(input.load_error, None);
        assert_eq!(input.runs, runs.map(|(budget, mem)| Run { budget, mem }));
    }

    #[test]
    fn reads_a_load_error() {
        let input = Input::parse("clause = \"A.1\"\r\nload_error = \"BadHeader\"\r\n").unwrap();
        assert_eq!(input.load_error.as_deref(), Some("BadHeader"));
        assert_eq!(input.runs, []);
    }

    #[test]
    fn refuses_what_it_does_not_understand() {
        for (text, reason) in [
            ("budgets = 3", "unknown key"),
            ("[exec]", "expected `key = value`"),
            ("budget = 3", "this belongs under `[[exec]]`"),
            ("[[exec]]\nbudget = 0", "the budget is not in 1..=65535"),
            ("[[exec]]\nbudget = 65536", "the budget is not in 1..=65535"),
            ("[[exec]]\nbudget = 0x10", "expected an integer"),
            ("[[exec]]\nmem = { 256 = 1 }", "the cell is not in 0..=255"),
            ("[[exec]]\nmem = { -1 = 1 }", "the cell is not in 0..=255"),
            ("[[exec]]\nmem = { 1 }", "expected `cell = value`"),
            ("[[exec]]\nmem = [1]", "expected `{ cell = value }`"),
            ("clause = B.2", "expected a string in quotes"),
            ("clause = \"B\" x", "expected a simple string"),
        ] {
            let line = text.lines().count();
            let expected = format!("case.toml, line {line}: {reason}");
            assert_eq!(error(text), expected, "{text}");
        }
    }
}
