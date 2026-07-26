use chrono::{DateTime, Utc};
use docker_domain::{LogEntry, LogStream};
use std::collections::VecDeque;

#[derive(Debug)]
pub struct LogBuffer {
    lines: VecDeque<LogEntry>,
    limit: usize,
    carry: String,
}

impl LogBuffer {
    pub fn new(limit: usize) -> Self {
        Self {
            lines: VecDeque::with_capacity(limit.min(1024)),
            limit: limit.max(1),
            carry: String::new(),
        }
    }

    pub fn push(&mut self, stream: LogStream, bytes: &[u8]) -> Vec<LogEntry> {
        let mut completed = Vec::new();
        self.carry.push_str(&String::from_utf8_lossy(bytes));
        while let Some(index) = self.carry.find('\n') {
            let line = self.carry.drain(..=index).collect::<String>();
            completed.push(self.push_line(stream, line.trim_end_matches(['\r', '\n'])));
        }
        completed
    }

    fn push_line(&mut self, stream: LogStream, line: &str) -> LogEntry {
        let (timestamp, text) = line
            .split_once(' ')
            .and_then(|(candidate, text)| {
                DateTime::parse_from_rfc3339(candidate)
                    .ok()
                    .map(|stamp| (Some(stamp.with_timezone(&Utc)), text))
            })
            .unwrap_or((None, line));
        let entry = LogEntry {
            timestamp,
            stream,
            text: text.into(),
        };
        self.lines.push_back(entry.clone());
        while self.lines.len() > self.limit {
            self.lines.pop_front();
        }
        entry
    }

    pub fn lines(&self) -> &VecDeque<LogEntry> {
        &self.lines
    }

    pub fn filtered(&self, search: &str, warnings: bool, errors: bool) -> Vec<&LogEntry> {
        let search = search.to_lowercase();
        self.lines
            .iter()
            .filter(|line| {
                let text = line.text.to_lowercase();
                let warning = text.contains("warn");
                let error = ["error", "fatal", "panic"]
                    .into_iter()
                    .any(|level| text.contains(level));
                (search.is_empty() || text.contains(&search))
                    && match (warnings, errors) {
                        (false, false) => true,
                        (true, false) => warning,
                        (false, true) => error,
                        (true, true) => warning || error,
                    }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_frames_and_evicts_old_lines() {
        let mut logs = LogBuffer::new(2);
        assert_eq!(logs.push(LogStream::Stdout, b"first\nsec").len(), 1);
        assert_eq!(logs.push(LogStream::Stdout, b"ond\nerror third\n").len(), 2);
        assert_eq!(logs.lines()[0].text, "second");
        assert_eq!(logs.filtered("", false, true)[0].text, "error third");
        assert_eq!(logs.filtered("", true, true).len(), 1);
    }
}
