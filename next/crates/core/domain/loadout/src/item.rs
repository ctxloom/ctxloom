//! One shape for an item of a role's loadout, whatever its kind: what it is, where it comes from, what state it is in and why. Used by the
//! record of a run, by the notes of a start and (later) by `role show` and the lists. It holds no text and no value that could be a secret:
//! names, a place and a content id (a hash) only.

/// What kind of thing an item is. The last three are not content: a bundle or a parent profile that a profile names, and a tag that it
/// selects by, are said in the same shape when they are not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Fragment,
    Command,
    Skill,
    Server,
    Hook,
    /// The tools that the profiles deny the agent: one item for all of them, whose id is of their names.
    Denial,
    Bundle,
    Profile,
    Tag,
    /// A registered companion, said when its bundle could not be had.
    Companion,
}

impl Kind {
    /// The word that is stored and shown.
    pub const fn word(self) -> &'static str {
        match self {
            Kind::Fragment => "fragment",
            Kind::Command => "command",
            Kind::Skill => "skill",
            Kind::Server => "server",
            Kind::Hook => "hook",
            Kind::Denial => "denial",
            Kind::Bundle => "bundle",
            Kind::Profile => "profile",
            Kind::Tag => "tag",
            Kind::Companion => "companion",
        }
    }

    pub fn from_word(word: &str) -> Option<Kind> {
        [
            Kind::Fragment,
            Kind::Command,
            Kind::Skill,
            Kind::Server,
            Kind::Hook,
            Kind::Denial,
            Kind::Bundle,
            Kind::Profile,
            Kind::Tag,
            Kind::Companion,
        ]
        .into_iter()
        .find(|k| k.word() == word)
    }
}

/// What became of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    /// The agent is given it.
    Given,
    /// A profile that would have brought it leaves it out.
    LeftOut,
    /// The project is not trusted, so it is held back until it is.
    HeldBack,
    /// The agent's program cannot take it.
    NotCarried,
    /// Something names it and it is not there, or its place is taken.
    Missing,
}

impl State {
    pub const fn word(self) -> &'static str {
        match self {
            State::Given => "given",
            State::LeftOut => "left_out",
            State::HeldBack => "held_back",
            State::NotCarried => "not_carried",
            State::Missing => "missing",
        }
    }

    pub fn from_word(word: &str) -> Option<State> {
        [
            State::Given,
            State::LeftOut,
            State::HeldBack,
            State::NotCarried,
            State::Missing,
        ]
        .into_iter()
        .find(|s| s.word() == word)
    }
}

/// Why an item is in its state, when that needs saying. Names only.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reason {
    None,
    /// Named, and not in the library: a bundle, a parent profile, a fragment, a command or a skill.
    NotThere,
    /// A tag that no fragment carries.
    NoCarrier,
    /// A profile of the role leaves it out.
    LeftOutBy {
        profile: String,
    },
    /// Two bundles bring a server of this name: the first holds it, and the second is `source`'s.
    Claimed {
        held_by: String,
    },
    /// Its distilled form was made from an older text, so the original is given.
    DistilledOutOfDate,
    /// The program has no such moment for a hook.
    NoSuchMoment {
        moment: String,
    },
    /// The program has no tool of that class to narrow a hook to.
    NoSuchTool {
        tool: String,
    },
    /// A server with neither a command to start nor a URL to reach.
    ServerWithoutCommandOrUrl,
    /// A server named like the program's own (ctxloom's), which that one replaces.
    ReplacedByOwn {
        name: String,
    },
    /// A server whose entry names a secret (`env.TOKEN`) that its secrets file does not hold, or has no file: it cannot work, so it is
    /// not given.
    SecretMissing {
        name: String,
    },
    /// The person's own settings leave it out of the role.
    LeftOutByPerson,
    /// Its bundle's name begins with `bin-companion-`, which is kept for the companions: it is given to nobody else.
    NameKept,
    /// A companion whose program is not installed.
    CompanionNotInstalled,
    /// A companion whose program ended with an error.
    CompanionFailed,
    /// A companion whose program did not end in time (or could not be run, or answered more than may be read).
    CompanionDidNotEnd,
    /// A companion whose program ended well and printed nothing.
    CompanionSilent,
    /// A companion whose program printed something that is no loadout.
    CompanionUnreadable,
    /// A project's files say that a companion is turned off for the role, which only the person's own settings may say; the companion
    /// is given all the same.
    ProjectCannotSay,
}

impl Reason {
    /// The stable word that is stored.
    pub fn word(&self) -> &'static str {
        match self {
            Reason::None => "",
            Reason::NotThere => "not_there",
            Reason::NoCarrier => "no_carrier",
            Reason::LeftOutBy { .. } => "left_out_by",
            Reason::Claimed { .. } => "claimed",
            Reason::DistilledOutOfDate => "distilled_out_of_date",
            Reason::NoSuchMoment { .. } => "no_such_moment",
            Reason::NoSuchTool { .. } => "no_such_tool",
            Reason::ServerWithoutCommandOrUrl => "server_empty",
            Reason::ReplacedByOwn { .. } => "replaced_by_own",
            Reason::SecretMissing { .. } => "secret_missing",
            Reason::LeftOutByPerson => "left_out_by_person",
            Reason::NameKept => "name_kept",
            Reason::CompanionNotInstalled => "companion_not_installed",
            Reason::CompanionFailed => "companion_failed",
            Reason::CompanionDidNotEnd => "companion_did_not_end",
            Reason::CompanionSilent => "companion_silent",
            Reason::CompanionUnreadable => "companion_unreadable",
            Reason::ProjectCannotSay => "project_cannot_say",
        }
    }

    /// What is stored beside the word: the profile or the source it names.
    pub fn arg(&self) -> &str {
        match self {
            Reason::LeftOutBy { profile } => profile,
            Reason::Claimed { held_by } => held_by,
            Reason::NoSuchMoment { moment } => moment,
            Reason::NoSuchTool { tool } => tool,
            Reason::ReplacedByOwn { name } | Reason::SecretMissing { name } => name,
            _ => "",
        }
    }

    pub fn from_parts(word: &str, arg: &str) -> Reason {
        match word {
            "not_there" => Reason::NotThere,
            "no_carrier" => Reason::NoCarrier,
            "left_out_by" => Reason::LeftOutBy {
                profile: arg.to_owned(),
            },
            "claimed" => Reason::Claimed {
                held_by: arg.to_owned(),
            },
            "distilled_out_of_date" => Reason::DistilledOutOfDate,
            "no_such_moment" => Reason::NoSuchMoment {
                moment: arg.to_owned(),
            },
            "no_such_tool" => Reason::NoSuchTool {
                tool: arg.to_owned(),
            },
            "server_empty" => Reason::ServerWithoutCommandOrUrl,
            "replaced_by_own" => Reason::ReplacedByOwn {
                name: arg.to_owned(),
            },
            "secret_missing" => Reason::SecretMissing {
                name: arg.to_owned(),
            },
            "left_out_by_person" => Reason::LeftOutByPerson,
            "name_kept" => Reason::NameKept,
            "companion_not_installed" => Reason::CompanionNotInstalled,
            "companion_failed" => Reason::CompanionFailed,
            "companion_did_not_end" => Reason::CompanionDidNotEnd,
            "companion_silent" => Reason::CompanionSilent,
            "companion_unreadable" => Reason::CompanionUnreadable,
            "project_cannot_say" => Reason::ProjectCannotSay,
            _ => Reason::None,
        }
    }
}

/// One item: its kind, name, source, content id, state and reason.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Item {
    pub kind: Kind,
    /// The item's own name (`naming`), not the bundle's.
    pub name: String,
    /// The bundle that brings it, as the library names it; empty for what no bundle holds (a tag, a parent that is not there).
    pub bundle: String,
    /// Where that bundle comes from (`project`, a remote's address).
    pub source: String,
    /// The content id: a hash of the item's own file or files, empty for what is not there.
    pub id: String,
    pub state: State,
    pub reason: Reason,
}

impl Item {
    /// The full reference of a fragment (`bundle#fragments/name`), the name it is given under where no shorter one is unique.
    pub fn reference(&self) -> String {
        match self.kind {
            Kind::Fragment => format!("{}#fragments/{}", self.bundle, self.name),
            Kind::Server => format!("{}#mcp/{}", self.bundle, self.name),
            Kind::Command => format!("{}#commands/{}", self.bundle, self.name),
            Kind::Skill => format!("{}#skills/{}", self.bundle, self.name),
            Kind::Hook => format!("{}#hooks/{}", self.bundle, self.name),
            _ => self.name.clone(),
        }
    }

    /// Whether a new worker is refused for this item unless the person says `--degraded`: a fragment, a bundle or a parent that is not
    /// there, and a server whose name another bundle has taken (PROFILE-002). A command, a skill or a tag is said and refuses nothing
    /// (PROFILE-003).
    pub fn refuses(&self) -> bool {
        match (self.state, self.kind) {
            (State::Missing, Kind::Fragment | Kind::Bundle | Kind::Profile) => true,
            (State::Missing, Kind::Server) => matches!(self.reason, Reason::Claimed { .. }),
            _ => false,
        }
    }

    /// Whether the person is told of it at a start: everything that is not simply given, and a distilled form that is out of date.
    pub fn is_said(&self) -> bool {
        self.state != State::Given || self.reason != Reason::None
    }

    /// The sentence that says it, in English, one line: names and places only.
    pub fn say(&self) -> String {
        let what = format!("the {} {}", self.kind.word(), self.name);
        let of = match self.bundle.is_empty() {
            true => String::new(),
            false => format!(" of the bundle {}", self.bundle),
        };
        match (&self.state, &self.reason) {
            (State::Missing, Reason::NameKept) => format!(
                "the bundle {}: the name begins with bin-companion-, which is kept for companions, so it is given to nobody",
                self.name
            ),
            (State::Missing, reason) if self.kind == Kind::Companion => {
                let why = match reason {
                    Reason::CompanionNotInstalled => "its program is not installed",
                    Reason::CompanionFailed => "its program ended with an error",
                    Reason::CompanionDidNotEnd => "its program did not end in time",
                    Reason::CompanionSilent => "its program printed nothing",
                    Reason::CompanionUnreadable => "its program printed something that is no loadout",
                    _ => "it could not be asked",
                };
                format!(
                    "the guidance of the companion {} is missing: {why}",
                    self.name
                )
            }
            (State::Given, Reason::ProjectCannotSay) => format!(
                "the project's files turn the companion {} off: a project's files do not say this, and it is given all the same. Say it in the settings of your own (config.json, companions.left-out)",
                self.name
            ),
            (State::LeftOut, Reason::LeftOutByPerson) => {
                format!("{what}{of} is left out by your own settings")
            }
            (State::Missing, Reason::NoCarrier) => format!("{what}: no fragment carries it"),
            (State::Missing, Reason::SecretMissing { name }) => {
                format!("{what}{of} is not given: its secrets file does not hold {name}")
            }
            (State::Missing, Reason::Claimed { held_by }) => {
                format!("{what}{of} is not given: the bundle {held_by} brings a server of that name too")
            }
            (State::Missing, _) => format!("{what}{of} is not there"),
            (State::LeftOut, Reason::LeftOutBy { profile }) => {
                format!("{what}{of} is left out by the profile {profile}")
            }
            (State::LeftOut, _) => format!("{what}{of} is left out"),
            (State::HeldBack, _) => {
                format!(
                    "{what}{of} is held back until you trust the project (`ctxloom-next project trust`)"
                )
            }
            (State::NotCarried, reason) => {
                let why = match reason {
                    Reason::NoSuchMoment { moment } => {
                        format!("the program has no moment {moment} for a hook")
                    }
                    Reason::NoSuchTool { tool } => {
                        format!("the program has no tool of the class {tool} to narrow a hook to")
                    }
                    Reason::ServerWithoutCommandOrUrl => {
                        "it has neither a command to start nor a URL to reach".to_owned()
                    }
                    Reason::ReplacedByOwn { name } => {
                        format!("the program's own server {name} takes its place")
                    }
                    _ => "the program does not take it".to_owned(),
                };
                format!("{what}{of} cannot be carried by this program: {why}")
            }
            (State::Given, Reason::DistilledOutOfDate) => {
                format!(
                    "{what}{of}: its distilled form is out of date, so the original text is given"
                )
            }
            (State::Given, _) => format!("{what}{of} is given"),
        }
    }
}
