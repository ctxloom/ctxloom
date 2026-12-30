//! What a start is made of, and what the outside gives for it. The reading (files, settings, trust, companions) is the host's and stands
//! behind [`Making`]; putting the launch together from what it gives and from what the session said is [`compose`], a function of its own.
//! Nothing here can hold a secret: an entry of a server is a name and a content id.

use std::sync::Arc;

use session::domain::StartWanted;
use words_v2::domain::{Launch, Piece, Place, Server, Urgency, Waits};

/// What the role, the library and the settings give for a start, as plain data.
#[derive(Clone, Debug, PartialEq)]
pub struct Admission {
    pub program: String,
    pub model: String,
    pub effort: String,
    pub permissions: String,
    pub guidance: Vec<Piece>,
    pub commands: Vec<Piece>,
    pub skills: Vec<Piece>,
    pub hooks: Vec<Piece>,
    pub denied: Vec<Piece>,
    pub servers: Vec<Server>,
    pub place: Place,
    pub waits: Waits,
    pub program_titles: bool,
    pub model_for_titles: bool,
    /// What is said to the person because something is missing or held back.
    pub missing: Vec<String>,
    /// Whether the project was trusted when the role was admitted.
    pub trusted: bool,
    /// Where the library's home layer was read from, so that the runner reads the entries of the servers from the same place; empty where
    /// the guidance does not come from a library.
    pub library_home: String,
    /// What the person's own settings leave out of the role: references of fragments and servers.
    pub leave_out: Vec<String>,
}

/// Why the outside refuses a start, in the page's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The role is refused by what judged it: the detail holds its code.
    Role { detail: String, roles: Vec<String> },
    /// The start needs the person's yes to run on the host.
    NeedsTheHost { detail: String },
    /// None of these.
    Other { detail: String },
}

/// The reading of a start. It blocks: the reactor calls it on a thread meant for that.
pub trait Making: Send + Sync {
    /// The start as the start-maker makes it: the role judged, and what the companions bring asked, once.
    fn admit(&self, wanted: &StartWanted) -> Result<Admission, Refused>;

    /// The role judged and nothing asked: what a request is told at once when the session is opened, before a start is made. The
    /// companions are programs that are run, and a request runs them once, in its start.
    fn judge(&self, wanted: &StartWanted) -> Result<Admission, Refused> {
        self.admit(wanted)
    }
}

/// The host's reading, held by the reactor. A named type, so that the reactor holds a field and no channel or table.
#[derive(Clone)]
pub struct StartMaking(Arc<dyn Making>);

impl StartMaking {
    pub fn new(making: Arc<dyn Making>) -> StartMaking {
        StartMaking(making)
    }

    pub(crate) fn making(&self) -> Arc<dyn Making> {
        Arc::clone(&self.0)
    }
}

/// The reading that refuses: what a handler made by the generated `register()` would have.
struct Nothing;

impl Making for Nothing {
    fn admit(&self, _: &StartWanted) -> Result<Admission, Refused> {
        Err(Refused::Other {
            detail: "session-app-without-making".to_owned(),
        })
    }
}

impl Default for StartMaking {
    fn default() -> StartMaking {
        StartMaking(Arc::new(Nothing))
    }
}

impl std::fmt::Debug for StartMaking {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StartMaking")
    }
}

/// The launch of the start that the session wants: what the files gave, and what the session said (the four of the first start win over
/// the role's, since they were chosen then). The session adds what it knows itself (the messages owed and which were given before).
pub fn compose(wanted: &StartWanted, admitted: Admission) -> Launch {
    let first = |chosen: &str, read: String| {
        if chosen.is_empty() {
            read
        } else {
            chosen.to_owned()
        }
    };
    Launch {
        run: wanted.run.clone(),
        why: wanted.why,
        conversation: wanted.conversation.clone(),
        owed: vec![],
        given_before: vec![],
        guidance: admitted.guidance,
        commands: admitted.commands,
        skills: admitted.skills,
        hooks: admitted.hooks,
        denied: admitted.denied,
        servers: admitted.servers,
        program: first(&wanted.setup.program, admitted.program),
        model: first(&wanted.setup.model, admitted.model),
        effort: first(&wanted.setup.effort, admitted.effort),
        // Kept nowhere: each start takes the permissions from the role as it is now (the worker's page, "What may start again").
        permissions: admitted.permissions,
        resumes_cut_turn: wanted.resumes_cut_turn,
        program_titles: admitted.program_titles,
        model_for_titles: admitted.model_for_titles,
        place: admitted.place,
        waits: admitted.waits,
        missing: admitted.missing,
        // [inferred] Every program takes a wake; the adapter says more where it can, and the run lowers to the least that serves.
        ways: vec![Urgency::Wake],
        titled: false,
        trusted: admitted.trusted,
        library_home: admitted.library_home,
        leave_out: admitted.leave_out,
        opening: wanted.opening.clone(),
        project_gave: wanted.setup.project_gave.clone(),
    }
}

#[cfg(test)]
#[path = "making.test.rs"]
mod tests;
