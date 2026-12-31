//! The words of every error that can reach the person: the program's own and those of the crates it is made of, each in
//! the catalog of the crate whose code it is.

use std::fmt;

use coded_diagnostic::Diagnostic;

/// This program's own en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// Every catalog, each named by the crate whose codes it holds (a code is that name, a dash, then the rest).
///
/// The codes that `engine-ports` makes begin `run-ports-`, and its catalog is named so.
pub fn sources() -> Vec<(&'static str, &'static str)> {
    vec![
        EN_US,
        worker_host::EN_US,
        worker_bus::EN_US,
        worker_ports::EN_US,
        runner_wire::EN_US,
        door_grpc::EN_US,
        worker_cli::EN_US,
        worker_config::EN_US,
        agent_tools::EN_US,
        engine_ports::EN_US,
        crate::programs::chosen().messages(),
        scope_systemd::EN_US,
        file_system::EN_US,
        file_lock::EN_US,
        bearer_token::EN_US,
        local_serve::EN_US,
        local_tls::EN_US,
        local_record::EN_US,
        local_dial::EN_US,
        library::EN_US,
        library_application::EN_US,
        content_fs::EN_US,
        config_files::EN_US,
        editor_process::EN_US,
        library_vcs::EN_US,
        container_rules::EN_US,
        container_ports::EN_US,
        container_app::EN_US,
    ]
}

/// The catalog that holds `code`: the one named by the longest crate name the code begins with.
fn catalog_of(code: &str) -> Option<&'static str> {
    sources()
        .into_iter()
        .filter(|(name, _)| {
            code.strip_prefix(name)
                .is_some_and(|rest| rest.starts_with('-'))
        })
        .max_by_key(|(name, _)| name.len())
        .map(|(_, ftl)| ftl)
}

struct Words<'a>(&'a dyn Diagnostic);

impl fmt::Display for Words<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match catalog_of(self.0.code()) {
            Some(ftl) => coded_diagnostic::catalog::render(ftl, self.0, f),
            None => coded_diagnostic::display(self.0, f),
        }
    }
}

/// The error in words, as the person is told it.
pub fn say(d: &dyn Diagnostic) -> String {
    Words(d).to_string()
}

#[cfg(test)]
#[path = "messages.test.rs"]
mod tests;
