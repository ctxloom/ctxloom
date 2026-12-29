//! What can be said after the name of a thing of the library: the words that look at it (`look`) and the words that change it
//! (`change`), as one list. A noun has no other words than these two.

use clap::Subcommand;

use crate::change;
use crate::look;

#[derive(Subcommand)]
pub enum RoleVerbs {
    #[command(flatten)]
    Look(look::RoleCommand),
    #[command(flatten)]
    Change(change::RoleChange),
}

#[derive(Subcommand)]
pub enum ProfileVerbs {
    #[command(flatten)]
    Look(look::ProfileCommand),
    #[command(flatten)]
    Change(change::ProfileChange),
}

#[derive(Subcommand)]
pub enum BundleVerbs {
    #[command(flatten)]
    Look(look::BundleCommand),
    #[command(flatten)]
    Change(change::BundleChange),
}

/// A fragment and a command of a bundle are items of the same kind of file, and have the same words.
#[derive(Subcommand)]
pub enum ItemVerbs {
    #[command(flatten)]
    Look(look::ItemCommand),
    #[command(flatten)]
    Change(change::FragmentChange),
}

#[derive(Subcommand)]
pub enum SkillVerbs {
    #[command(flatten)]
    Look(look::ItemCommand),
    #[command(flatten)]
    Change(change::SkillChange),
}

#[derive(Subcommand)]
pub enum ServerVerbs {
    #[command(flatten)]
    Look(look::ItemCommand),
    #[command(flatten)]
    Change(change::ServerChange),
}
