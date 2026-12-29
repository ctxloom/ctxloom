//! What `collect` is handed of the library: plain data, no files. The adapter that reads the library (ctxloom-next) writes it; every
//! reference is already in the spelling the catalog uses, so that two spellings of one bundle are one here.

/// An item of a bundle: its name, content id, and the tags it carries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Piece {
    pub name: String,
    pub id: String,
    pub tags: Vec<String>,
    /// For a fragment: the distilled form that it has, if any.
    pub distilled: Option<DistilledForm>,
}

/// A fragment's distilled form, and whether it was made from the text as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DistilledForm {
    pub fresh: bool,
}

/// One bundle of the library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bundle {
    /// The bundle as profiles name it.
    pub reference: String,
    /// Where it comes from.
    pub source: String,
    pub fragments: Vec<Piece>,
    pub commands: Vec<Piece>,
    pub skills: Vec<Piece>,
    pub servers: Vec<Piece>,
    pub hooks: Vec<Piece>,
}

/// Everything the library holds, in the order the library lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    pub bundles: Vec<Bundle>,
    /// Whether distilled forms are preferred (`config.content_form`).
    pub prefer_distilled: bool,
    /// The references of bundles that exist and are not given to anybody: their name is kept for another use (`bin-companion-`'s, for the
    /// companions). A profile that names one says so, and gets nothing of it.
    pub reserved: Vec<String>,
}

impl Catalog {
    pub fn bundle(&self, reference: &str) -> Option<&Bundle> {
        self.bundles.iter().find(|b| b.reference == reference)
    }
}

/// A single item a profile names: in a bundle, or, with no bundle, by its bare name in any bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub bundle: Option<String>,
    pub name: String,
}

impl Ask {
    pub fn of(bundle: &str, name: &str) -> Ask {
        Ask {
            bundle: Some(bundle.to_owned()),
            name: name.to_owned(),
        }
    }

    pub fn bare(name: &str) -> Ask {
        Ask {
            bundle: None,
            name: name.to_owned(),
        }
    }

    pub(crate) fn matches(&self, bundle: &str, name: &str) -> bool {
        self.name == name && self.bundle.as_deref().is_none_or(|b| b == bundle)
    }
}

/// A profile of the role with its parents already folded in, as the library resolves them: what it and its parents bring, and what it and
/// its parents leave out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    /// Parents that the library could not load.
    pub missing_parents: Vec<String>,
    /// Whole bundles, by reference.
    pub bundles: Vec<String>,
    /// Single fragments, commands and skills.
    pub fragments: Vec<Ask>,
    pub commands: Vec<Ask>,
    pub skills: Vec<Ask>,
    /// Tags that select fragments in every bundle.
    pub tags: Vec<String>,
    pub leave_out_fragments: Vec<Ask>,
    pub leave_out_servers: Vec<Ask>,
}

/// What a role is given besides what its profiles name, and what the person leaves out of all of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Besides {
    /// Bundles that every profile of the role reaches whatever it picks: a registered companion's. They are reached as a bundle of the
    /// profile is, so a profile leaves out of them as it does of its own, and the order does not know where they came from.
    pub registered: Vec<String>,
    /// What the person's own settings leave out of everything the role reaches, whichever profile reaches it.
    pub leave_out_fragments: Vec<Ask>,
    pub leave_out_servers: Vec<Ask>,
}
