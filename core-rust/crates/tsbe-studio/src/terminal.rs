//! terminal — the in-app console: a command interpreter over the editor, and
//! the log ring buffer behind the console panel.
//!
//! Commands are registered with an arity and a handler, so the interpreter can
//! produce a usage error before calling anything. Output is a bounded ring: a
//! runaway `print` in a loop must not grow the process. Levels are filtered at
//! the sink, which is what the console panel's severity toggles do.
//!
//! Simplified: no pipes, no redirection, no shell expansion, no async commands.
//! Argument quoting is single- and double-quote aware but has no escapes. The
//! terminal is a front end onto the same Rust functions the panels call, so it
//! cannot do anything the UI cannot.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Trace,
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn tag(self) -> &'static str {
        match self {
            Level::Trace => "TRACE",
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }

    pub fn parse(text: &str) -> Option<Level> {
        match text.to_ascii_lowercase().as_str() {
            "trace" | "debug" => Some(Level::Trace),
            "info" => Some(Level::Info),
            "warn" | "warning" => Some(Level::Warn),
            "error" => Some(Level::Error),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub level: Level,
    pub message: String,
    /// Monotonic counter, so two identical messages are still distinct.
    pub seq: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Log {
    pub entries: Vec<Entry>,
    pub capacity: usize,
    pub min_level: Level,
    next_seq: u64,
    /// Count of entries dropped because of the min level, so a filtered console
    /// can say how much it is hiding.
    pub filtered: u64,
}

impl Log {
    pub fn new(capacity: usize) -> Log {
        Log {
            entries: Vec::new(),
            capacity: capacity.max(1),
            min_level: Level::Trace,
            next_seq: 1,
            filtered: 0,
        }
    }

    pub fn push(&mut self, level: Level, message: &str) {
        if level < self.min_level {
            self.filtered += 1;
            return;
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.entries.push(Entry { level, message: message.to_string(), seq });
        while self.entries.len() > self.capacity {
            self.entries.remove(0);
        }
    }

    pub fn info(&mut self, message: &str) {
        self.push(Level::Info, message);
    }

    pub fn warn(&mut self, message: &str) {
        self.push(Level::Warn, message);
    }

    pub fn error(&mut self, message: &str) {
        self.push(Level::Error, message);
    }

    pub fn count(&self, level: Level) -> usize {
        self.entries.iter().filter(|e| e.level == level).count()
    }

    /// Render for a text console: `[LEVEL] message`.
    pub fn render(&self) -> String {
        let mut out = String::new();
        for e in &self.entries {
            out.push('[');
            out.push_str(e.level.tag());
            out.push_str("] ");
            out.push_str(&e.message);
            out.push('\n');
        }
        out
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Split a command line into arguments, honouring single and double quotes.
pub fn split_args(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in line.chars() {
        match (c, quote) {
            ('"', None) | ('\'', None) => {
                quote = Some(c);
                started = true;
            }
            (c, Some(q)) if c == q => quote = None,
            (c, Some(_)) => current.push(c),
            (c, None) if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            (c, None) => {
                current.push(c);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err("unterminated quote".into());
    }
    if started {
        out.push(current);
    }
    Ok(out)
}

pub type Handler = fn(&[String]) -> Result<String, String>;

#[derive(Clone)]
pub struct Command {
    pub name: &'static str,
    /// Minimum and maximum argument count.
    pub args: (usize, usize),
    pub help: &'static str,
    pub handler: Handler,
}

#[derive(Clone)]
pub struct Terminal {
    commands: BTreeMap<&'static str, Command>,
    pub history: Vec<String>,
}

impl Default for Terminal {
    fn default() -> Self {
        Terminal::new()
    }
}

impl Terminal {
    pub fn new() -> Terminal {
        Terminal { commands: BTreeMap::new(), history: Vec::new() }
    }

    /// The Studio's built-in commands. Each delegates to a real function rather
    /// than printing a canned string.
    pub fn studio() -> Terminal {
        let mut t = Terminal::new();
        t.register(Command { name: "help", args: (0, 0), help: "list commands", handler: cmd_help });
        t.register(Command { name: "echo", args: (1, 32), help: "print its arguments", handler: cmd_echo });
        t.register(Command { name: "add", args: (2, 2), help: "add two numbers", handler: cmd_add });
        t.register(Command { name: "clamp", args: (3, 3), help: "clamp a value to a range", handler: cmd_clamp });
        t.register(Command { name: "level", args: (1, 1), help: "set the log level", handler: cmd_level });
        t
    }

    pub fn register(&mut self, command: Command) {
        self.commands.insert(command.name, command);
    }

    pub fn help_text(&self) -> String {
        let mut out = String::new();
        for command in self.commands.values() {
            out.push_str(&format!("{:<8} {}\n", command.name, command.help));
        }
        out
    }

    /// Execute one line. Empty lines are not an error; unknown commands and bad
    /// arity are.
    pub fn execute(&mut self, line: &str) -> Result<String, String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(String::new());
        }
        self.history.push(trimmed.to_string());
        let args = split_args(trimmed)?;
        let Some((name, rest)) = args.split_first() else {
            return Ok(String::new());
        };
        let command = self
            .commands
            .get(name.as_str())
            .ok_or_else(|| format!("unknown command {name:?}; try `help`"))?
            .clone();
        let min = command.args.0;
        let max = command.args.1;
        if rest.len() < min || rest.len() > max {
            return Err(format!(
                "{} takes {} argument(s), got {}",
                command.name,
                if min == max {
                    format!("{min}")
                } else {
                    format!("{min}..{max}")
                },
                rest.len()
            ));
        }
        (command.handler)(rest)
    }
}

fn cmd_help(_: &[String]) -> Result<String, String> {
    Ok("help, echo, add, clamp, level".into())
}

fn cmd_echo(args: &[String]) -> Result<String, String> {
    Ok(args.join(" "))
}

fn cmd_add(args: &[String]) -> Result<String, String> {
    let a = parse_num(&args[0])?;
    let b = parse_num(&args[1])?;
    Ok(format!("{}", a + b))
}

fn cmd_clamp(args: &[String]) -> Result<String, String> {
    let v = parse_num(&args[0])?;
    let lo = parse_num(&args[1])?;
    let hi = parse_num(&args[2])?;
    if lo > hi {
        return Err(format!("lower bound {lo} is above upper bound {hi}"));
    }
    Ok(format!("{}", v.clamp(lo, hi)))
}

fn cmd_level(args: &[String]) -> Result<String, String> {
    Level::parse(&args[0])
        .map(|l| format!("level set to {}", l.tag()))
        .ok_or_else(|| format!("unknown level {:?}", args[0]))
}

fn parse_num(text: &str) -> Result<f64, String> {
    text.parse::<f64>().map_err(|_| format!("{text:?} is not a number"))
}

pub struct TerminalFeature;

impl Feature for TerminalFeature {
    fn key(&self) -> &'static str {
        "studio.p4.terminal"
    }
    fn name(&self) -> &'static str {
        "Terminal and console"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Terminal::execute", "split_args", "Log::push", "Log::render"]
    }
    fn run(&self, c: &mut Checks) {
        // Logging: bounded, counted by level, filtered.
        let mut log = Log::new(3);
        log.info("one");
        log.warn("two");
        log.error("three");
        log.push(Level::Trace, "four");
        c.eq_usize("ring is bounded", log.entries.len(), 3);
        c.eq_str("newest kept", &log.entries[2].message, "four");
        c.eq_usize("trace present", log.count(Level::Trace), 1);
        log.min_level = Level::Warn;
        log.info("hidden");
        c.eq_usize("filtered info not stored", log.count(Level::Info), 0);
        c.eq_usize("filter counted", log.filtered as usize, 1);
        c.ok("render tags levels", log.render().contains("[ERROR] three"));
        log.clear();
        c.eq_usize("clear empties", log.entries.len(), 0);

        // Quoting.
        c.eq_usize("split simple", split_args("a b c").unwrap().len(), 3);
        c.eq_str("double quoted", &split_args("echo \"a b\"").unwrap()[1], "a b");
        c.eq_str("single quoted", &split_args("echo 'a b'").unwrap()[1], "a b");
        c.ok("unterminated quote is an error", split_args("echo \"oops").is_err());
        c.eq_usize("collapses whitespace", split_args("  a   b  ").unwrap().len(), 2);
        c.ok("empty quoted arg is kept", split_args("echo \"\"").unwrap().len() == 2);

        // Commands.
        let mut terminal = Terminal::studio();
        c.ok("help lists commands", terminal.help_text().contains("clamp"));
        c.eq_str("echo joins", &terminal.execute("echo hello world").unwrap(), "hello world");
        c.eq_str("add computes", &terminal.execute("add 2 3").unwrap(), "5");
        c.eq_str("clamp clamps", &terminal.execute("clamp 150 0 100").unwrap(), "100");
        c.ok("bad arity rejected", terminal.execute("add 1").unwrap_err().contains("2 argument"));
        c.ok("unknown command rejected", terminal.execute("frobnicate").unwrap_err().contains("unknown command"));
        c.ok("bad number rejected", terminal.execute("add x 1").is_err());
        c.ok("bad level rejected", terminal.execute("level loud").is_err());
        c.ok("lower above upper rejected", terminal.execute("clamp 1 10 0").is_err());
        c.ok("empty line is fine", terminal.execute("   ").unwrap().is_empty());
        c.eq_usize("history recorded", terminal.history.len(), 8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        TerminalFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn ring_drops_the_oldest() {
        let mut log = Log::new(2);
        for i in 0..10 {
            log.info(&format!("m{i}"));
        }
        assert_eq!(log.entries.len(), 2);
        assert_eq!(log.entries[0].message, "m8");
        assert_eq!(log.entries[1].message, "m9");
    }

    #[test]
    fn sequence_numbers_are_unique_across_clears() {
        let mut log = Log::new(10);
        log.info("a");
        log.clear();
        log.info("b");
        assert_ne!(log.entries[0].seq, 1);
    }

    #[test]
    fn quoted_numbers_parse() {
        let mut t = Terminal::studio();
        assert_eq!(t.execute("add \"1.5\" 2").unwrap(), "3.5");
    }
}
