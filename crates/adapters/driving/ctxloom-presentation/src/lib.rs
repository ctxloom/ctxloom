//! What every ctxloom command says its answer through: a [`Speaker`].
//!
//! Under text, the value is words on standard output and what was noticed
//! (and the failure) are words on the error stream. Under json, the whole
//! invocation is ONE document on standard output, `{tidemark, source, type,
//! value, notes, error}` (`presentation::Envelope`): the value, the notes
//! said on the way, and, when the command failed, its error with no value.
//! A stream (`top`, `transcript show --follow`, `container build`) writes one
//! such document per line and ends with a line carrying `error` when it
//! fails.
//!
//! A value names its schema, the envelope's `type`: a proto message by its
//! full name ([`SchemaName`], generated with the messages), anything else by
//! a name its crate declares ([`schema!`], `ctxloom.cli.v1.<Name>`).

use std::io::{self, Write};
use std::ops::Deref;

mod label;
mod log;

pub use label::project_label;
pub use log::write_log_line;

use cli_support::{Failure, Said, Voice};
use coded_diagnostic::{Diagnostic, Report, Severity};
use daemon_proto::{Lifted, Lifts, SchemaName};
use presentation::{Catalog, Format, Typed};
use serde::{Serialize, Serializer};

/// The message the daemon served (`ctxloom.v1`), as the `ctxloom.v2` message `V`
/// an answer carries: the same fields, whole, its enum values by
/// `ctxloom.v2`'s names. The caller names the failure a refusal is.
pub fn as_v2<V: Lifts>(served: &V::V1) -> Result<V, Lifted>
where
    V::V1: Clone,
{
    V::from_v1(served.clone())
}

/// The program, as the `source` of every document and the prefix of its own
/// codes.
pub const PROG: &str = "ctxloom";

/// The message of [`PREVIEWED`], for the catalog of a program that says it.
pub const EN_US: presentation::Source = (PROG, include_str!("../locales/en-US/messages.ftl"));

/// The code of the note a preview carries: what was printed is what would be
/// applied, and `apply_command` applies it.
pub const PREVIEWED: &str = "ctxloom-previewed";

/// The schema name of a value that is not a proto message.
pub trait Schema {
    /// `ctxloom.cli.v1.<Name>`: a version in the name, so a changed shape is
    /// a new name.
    const NAME: &'static str;
}

/// Declare the schema `Name` of a value (`ctxloom.cli.v1.Name`), the marker
/// a [`Speaker::document`] call names.
#[macro_export]
macro_rules! schema {
    ($(#[$meta:meta])* $marker:ident = $name:literal) => {
        $(#[$meta])*
        pub(crate) struct $marker;

        impl $crate::Schema for $marker {
            const NAME: &'static str = $name;
        }
    };
}

/// A value held to the schema `S` names.
pub struct Document<'a, S, T>(&'a T, std::marker::PhantomData<S>);

impl<'a, S, T> Document<'a, S, T> {
    pub(crate) fn of(value: &'a T) -> Document<'a, S, T> {
        Document(value, std::marker::PhantomData)
    }
}

impl<S: Schema, T: Serialize> Typed for Document<'_, S, T> {
    const TYPE: &'static str = S::NAME;
}

impl<S, T: Serialize> Serialize for Document<'_, S, T> {
    fn serialize<Z: Serializer>(&self, serializer: Z) -> Result<Z::Ok, Z::Error> {
        self.0.serialize(serializer)
    }
}

/// A proto message, typed by its full name.
pub struct Message<'a, M>(&'a M);

impl<M: SchemaName + Serialize> Typed for Message<'_, M> {
    const TYPE: &'static str = M::FULL_NAME;
}

impl<M: Serialize> Serialize for Message<'_, M> {
    fn serialize<Z: Serializer>(&self, serializer: Z) -> Result<Z::Ok, Z::Error> {
        self.0.serialize(serializer)
    }
}

/// Notes a command has not said yet, taken as the document is written.
type Pending = Box<dyn Fn() -> Vec<Box<dyn Diagnostic>> + Send + Sync>;

/// How an invocation answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Answering {
    /// One document on standard output (under json): the value, the notes
    /// and the error.
    #[default]
    Document,
    /// One document a line (`top`, a transcript, a build's events): a
    /// failure ends the stream with a line carrying its `error`.
    Stream,
    /// Standard output belongs to a protocol the program speaks with another
    /// (an engine's hook, an MCP client): nothing of ctxloom's is printed
    /// there, and each note and the failure is one entry of the error
    /// stream, a line of its own.
    Protocol,
    /// The daemon's own processes (`serve`, `supervise`): no standard
    /// output, and their error stream is `daemon.log`, so each note and the
    /// failure is one envelope line of it, written by [`write_log_line`]'s
    /// writer.
    Log,
}

/// One invocation's voice: its format, its catalog and the document it is
/// writing. It dereferences to the [`Catalog`], so what words a diagnostic
/// takes it gives too.
pub struct Speaker<'c> {
    voice: Voice<'c>,
    catalog: &'c Catalog,
    format: Format,
    entries: bool,
    /// Each note and the failure is an envelope line of the daemon's log.
    log: bool,
    stream: bool,
    /// What a command learns only as it ends (the daemon's standing warnings
    /// its answers carried), asked for as the document is written so that
    /// it is in it.
    pending: std::sync::Mutex<Option<Pending>>,
    /// Whether the document's answer has been written: a failure that follows
    /// it cannot be a second document.
    answered: std::sync::atomic::AtomicBool,
    /// Every line said, whatever the format: what a test reads.
    #[cfg(any(test, feature = "test-support"))]
    said: std::sync::Mutex<Vec<presentation::line::Line>>,
}

impl<'c> Speaker<'c> {
    /// A speaker for one document in `format`.
    pub fn new(format: Format, catalog: &'c Catalog) -> Speaker<'c> {
        Speaker {
            voice: Voice::new(PROG, format, catalog),
            catalog,
            format,
            entries: false,
            log: false,
            stream: false,
            pending: std::sync::Mutex::new(None),
            answered: std::sync::atomic::AtomicBool::new(false),
            #[cfg(any(test, feature = "test-support"))]
            said: std::sync::Mutex::default(),
        }
    }

    /// A speaker whose every answer is one line of a stream.
    pub fn streaming(format: Format, catalog: &'c Catalog) -> Speaker<'c> {
        Speaker {
            voice: Voice::new(PROG, format, catalog).stream(),
            stream: true,
            ..Speaker::new(format, catalog)
        }
    }

    /// A speaker for a command that answers `how`.
    pub fn answering(how: Answering, format: Format, catalog: &'c Catalog) -> Speaker<'c> {
        match how {
            Answering::Document => Speaker::new(format, catalog),
            Answering::Stream => Speaker::streaming(format, catalog),
            Answering::Protocol => Speaker {
                entries: true,
                ..Speaker::new(format, catalog)
            },
            Answering::Log => Speaker {
                log: true,
                ..Speaker::new(format, catalog)
            },
        }
    }

    /// The format this speaks in.
    pub fn format(&self) -> Format {
        self.format
    }

    /// Whether the answer is the one document of a machine's reader (every
    /// format but text).
    pub fn structured(&self) -> bool {
        self.format.structured()
    }

    /// The catalog the words come from.
    pub fn catalog(&self) -> &'c Catalog {
        self.catalog
    }

    /// Say `said`: words on `err` under text, a line held for the document
    /// under json.
    pub fn say(&self, said: Said<'_>, err: &mut dyn Write) {
        #[cfg(any(test, feature = "test-support"))]
        self.said
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(self.voice.line(said));
        if self.log {
            let line = self.voice.line(said);
            let _ = match said {
                Said::Failure(_) | Said::Usage(_) => log::write_failure(err, &line),
                Said::Notice(_) | Said::Error(_) => log::write_note(err, &line),
            };
            return;
        }
        if self.entries {
            let line = self.voice.line(said);
            let _ = presentation::write_entry(err, self.format, &line);
            return;
        }
        let _ = self.voice.say(said, err);
    }

    /// Say `notice` as a note of the document.
    pub fn notice(&self, notice: &dyn Diagnostic, err: &mut dyn Write) {
        self.say(Said::Notice(notice), err);
    }

    /// Say each of `notices`.
    pub fn notices<N: Diagnostic>(&self, notices: &[N], err: &mut dyn Write) {
        for notice in notices {
            self.notice(notice, err);
        }
    }

    /// Say that what is answered is a preview: `apply_command` applies it.
    pub fn previewed(&self, apply_command: &str, err: &mut dyn Write) {
        let note = Report::new(PREVIEWED)
            .with_severity(Severity::Info)
            .arg("apply_command", apply_command);
        self.notice(&note, err);
    }

    /// The command ended in `failure`: said as its `error`.
    ///
    /// A command whose answer holds the problems it fails for says the
    /// failure through [`Speaker::answer_failed`], which writes ONE document
    /// with both; a failure returned after that answer is already said, and
    /// is not said again.
    pub fn failed(&self, failure: &Failure, err: &mut dyn Write) {
        let answered = self.answered.load(std::sync::atomic::Ordering::SeqCst);
        if answered && self.structured() && !self.stream {
            return;
        }
        self.drain_pending();
        self.say(Said::Failure(failure), err);
    }

    /// Have `taken` asked for, as the document is written, the notes the
    /// command has not said yet: under json they are then in it, not after
    /// it. Under text they are the command's to say as it ends.
    pub fn pending_with(
        &self,
        taken: impl Fn() -> Vec<Box<dyn Diagnostic>> + Send + Sync + 'static,
    ) {
        *self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(taken));
    }

    /// Say what is pending, as notes of the document.
    fn drain_pending(&self) {
        if !self.structured() {
            return;
        }
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for note in pending.iter().flat_map(|taken| taken()) {
            self.say(Said::Notice(&*note), &mut io::sink());
        }
    }

    fn answer_written(&self) {
        self.drain_pending();
        self.answered
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Every line said so far, in any format.
    #[cfg(any(test, feature = "test-support"))]
    pub fn said(&self) -> Vec<presentation::line::Line> {
        self.said
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// `said` as the line this speaks it: what a document carries, a catalog
    /// test reads.
    pub fn line(&self, said: Said<'_>) -> presentation::line::Line {
        self.voice.line(said)
    }

    /// The answer `message`, a proto message: its proto3 JSON as the
    /// document's value, or `text`'s words.
    pub fn answer<M: SchemaName + Serialize>(
        &self,
        out: &mut dyn Write,
        message: &M,
        text: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        self.answer_written();
        self.voice.answer(out, &Message(message), text)
    }

    /// The answer `value`, held to the schema `S` declares.
    pub fn document<S: Schema, T: Serialize>(
        &self,
        out: &mut dyn Write,
        value: &T,
        text: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        self.answer_written();
        self.voice.answer(
            out,
            &Document::<S, T>(value, std::marker::PhantomData),
            text,
        )
    }

    /// The answer `message` of a command that failed: ONE document holding
    /// the proto message as its `value` and `failure` as its `error`; under
    /// text the words, and the failure said on `err`. The exit stays the
    /// caller's. The failure is said here, so returning it afterwards says
    /// nothing twice.
    pub fn answer_failed<M: SchemaName + Serialize>(
        &self,
        (out, err): (&mut dyn Write, &mut dyn Write),
        message: &M,
        failure: &Failure,
        text: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        self.fold(failure, err);
        self.voice.answer_failed(out, &Message(message), text)
    }

    /// [`Speaker::answer_failed`] for a value held to the schema `S` declares.
    pub fn document_failed<S: Schema, T: Serialize>(
        &self,
        (out, err): (&mut dyn Write, &mut dyn Write),
        value: &T,
        failure: &Failure,
        text: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        self.fold(failure, err);
        self.voice.answer_failed(
            out,
            &Document::<S, T>(value, std::marker::PhantomData),
            text,
        )
    }

    /// Say `failure` so that the answer written next carries it.
    fn fold(&self, failure: &Failure, err: &mut dyn Write) {
        self.drain_pending();
        self.say(Said::Failure(failure), err);
        self.answered
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// End the command: under json, a failure said is written as the
    /// document that carries it.
    pub fn close(&self, out: &mut dyn Write) -> io::Result<()> {
        self.voice.close(out)
    }
}

impl Deref for Speaker<'_> {
    type Target = Catalog;

    fn deref(&self) -> &Catalog {
        self.catalog
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
