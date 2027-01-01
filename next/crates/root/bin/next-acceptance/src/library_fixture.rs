//! A project's library as a scenario sets it: bundles of fragments, roles that name them, and what the project brings besides. Written
//! as the files of today's ctxloom (`.ctxloom/config.yaml`, `content/bundles/v2/<bundle>/...`), which ctxloom-next reads; no
//! command writes them, as Alice's editor does not.

use std::path::Path;

use crate::driver::layout::RoleSpec;

/// How a companion's program answers when it is asked for its loadout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// With a loadout that brings its fragments.
    Brings,
    /// There is no program of that name.
    NotInstalled,
    /// It ends with an error.
    Errors,
    /// It does not end.
    Hangs,
    /// It writes for ever.
    Endless,
    /// It starts a helper that does not end, answers and exits.
    Leaves,
}

/// A companion of a scenario: the program (`ctxloom-companion-NAME`, in the folder that the programs of the test are found in), and who
/// registered it.
#[derive(Clone, Debug)]
pub struct Companion {
    pub name: String,
    /// The fragments its loadout brings, each with its text.
    pub fragments: Vec<(String, String)>,
    pub how: How,
    /// In Alice's own library, which registers it.
    pub registered_by_alice: bool,
    /// The program is run where it ran: a file `NAME.ran` beside it holds a line for each time.
    pub ran: bool,
    /// More of the `run:` section that its loadout holds, indented by two (a server, a hook).
    pub more: String,
    /// What the program prints, on both outputs, before it does what `how` says.
    pub prints: String,
    /// The section `container:` of its loadout, as the document has it (from `container:` on, at the top level): what it needs in a
    /// container.
    pub container: String,
}

impl Companion {
    pub fn new(name: &str) -> Companion {
        Companion {
            name: name.to_owned(),
            fragments: Vec::new(),
            how: How::Brings,
            registered_by_alice: true,
            ran: false,
            more: String::new(),
            prints: String::new(),
            container: String::new(),
        }
    }

    /// The file that holds the process numbers of the helpers that its program started.
    pub fn pids_file(&self, bin: &Path) -> std::path::PathBuf {
        bin.join(format!("{}.pids", self.name))
    }

    /// The file that holds how many times it was run: one line each.
    pub fn ran_file(&self, bin: &Path) -> std::path::PathBuf {
        bin.join(format!("{}.ran", self.name))
    }
}

/// The programs of the companions, in `bin`: each marks that it was run, and answers as it is to.
pub fn write_companions(bin: &Path, companions: &[Companion]) {
    for c in companions {
        let program = bin.join(format!("ctxloom-companion-{}", c.name));
        if c.how == How::NotInstalled {
            let _ = std::fs::remove_file(&program);
            continue;
        }
        let mut yaml = String::from("run:\n  version: 1.0.0\n  fragments:\n");
        for (name, text) in &c.fragments {
            yaml.push_str(&format!("    {name}:\n      content: \"{text}\"\n"));
        }
        yaml.push_str(&c.more);
        yaml.push_str(&c.container);
        let loadout = bin.join(format!("{}.loadout", c.name));
        put(&loadout, &yaml);
        let body = match c.how {
            How::Errors => "exit 3\n".to_owned(),
            How::Hangs => format!(
                "sleep 600 &\necho $! >> '{}'\nwait\n",
                c.pids_file(bin).display()
            ),
            How::Endless => "exec yes\n".to_owned(),
            How::Leaves => format!(
                "sleep 600 >/dev/null 2>&1 &\necho $! >> '{}'\ncat '{}'\n",
                c.pids_file(bin).display(),
                loadout.display()
            ),
            _ => format!("cat '{}'\n", loadout.display()),
        };
        let prints = match c.prints.is_empty() {
            true => String::new(),
            false => format!("echo '{0}'\necho '{0}' >&2\n", c.prints),
        };
        let script = format!(
            "#!/bin/sh\necho ran >> '{}'\n{prints}{body}",
            c.ran_file(bin).display()
        );
        if std::fs::read_to_string(&program).is_ok_and(|now| now == script) {
            continue;
        }
        let part = bin.join(format!("ctxloom-companion-{}.part", c.name));
        std::fs::write(&part, script).expect("a companion's program");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))
            .expect("executable");
        std::fs::rename(&part, &program).expect("a companion's program in place");
    }
}

/// One fragment of a bundle, and the premise its file has, if any (`description` in its front matter).
#[derive(Clone, Debug)]
pub struct Fragment {
    pub name: String,
    pub text: String,
    pub premise: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Fixture {
    /// The bundles by name, in the order given.
    pub bundles: Vec<(String, Vec<Fragment>)>,
    /// The roles by name, each with the bundles its profile names.
    pub roles: Vec<(String, Vec<String>)>,
    /// A hook (its command) and a server (its name and command) that the project's bundle `project` brings.
    pub hook: Option<(String, String)>,
    pub server: Option<(String, String, String)>,
    /// A server that a bundle of the scenario brings: the bundle and the server's name.
    pub servers: Vec<(String, String)>,
    /// What a role's profile says besides the bundles it names: lines of YAML, appended to the profile (parents, single items, tags).
    pub profile_extra: Vec<(String, String)>,
    /// The permissions the roles say: prompts off, which only a trusted project may bring.
    pub prompts_off: bool,
    /// A command that a bundle of the scenario brings: the bundle and the command's name.
    pub commands: Vec<(String, String)>,
    /// A skill that a bundle of the scenario brings: the bundle and the skill's name.
    pub skills: Vec<(String, String)>,
    /// Profiles that the scenario writes whole (their name and the YAML of the file), and which profiles a role names (all of its own
    /// name where it says none).
    pub profiles: Vec<(String, String)>,
    pub role_profiles: Vec<(String, Vec<String>)>,
    /// The model the roles name (`engines.claude-code.model`), when a scenario runs a real one.
    pub model: Option<String>,
    /// The companions that the project's own file registers, each with its state word (`enabled`, `disabled`).
    pub project_companions: Vec<(String, String)>,
    /// The library asks for the distilled form of a fragment where there is one (`config.content_form`).
    pub distilled_form: bool,
    /// The bundles that the project has pulled, as today's ctxloom leaves them: each with its files (path in the bundle, text). Written
    /// under `cache/bundles/` at one commit, with their identity, and named in `lock.yaml`.
    pub pulled: Vec<(String, Vec<(String, String)>)>,
    /// Pulled bundles that the lock pins and whose trees are not on the machine.
    pub not_on_the_machine: Vec<String>,
}

/// The repository that the pulled bundles of a scenario come from, as a reference names it.
pub const PULLED_REPOSITORY: &str = "ctxloom+git://example.org/owner/repo//bundles";
/// The commit that they are pinned at.
pub const PULLED_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

impl Fixture {
    /// The skills that the bundle `bundle` brings, written into its folder `dir`.
    fn write_skills(&self, bundle: &str, dir: &Path) {
        for (_, skill) in self.skills.iter().filter(|(b, _)| b == bundle) {
            put(
                &dir.join(format!("skills/{skill}/SKILL.md")),
                &format!(
                    "---\nname: {skill}\ndescription: the skill {skill}\n---\nBODY-OF-{skill}\n"
                ),
            );
        }
    }

    /// The reference of the pulled bundle `name`, as a profile names it.
    pub fn pulled_ref(name: &str) -> String {
        format!("{PULLED_REPOSITORY}/{name}")
    }

    /// A file of the pulled bundle `bundle` (a profile, a fragment).
    pub fn pulled_file(&mut self, bundle: &str, path: &str, text: &str) {
        if !self.pulled.iter().any(|(n, _)| n == bundle) {
            self.pulled.push((bundle.to_owned(), Vec::new()));
        }
        self.pulled
            .iter_mut()
            .find(|(n, _)| n == bundle)
            .expect("just made")
            .1
            .push((path.to_owned(), text.to_owned()));
    }

    /// The pulled bundles' trees and the lock that names them, as `ctxloom deps pull` leaves them.
    fn write_pulled(&self, app: &Path) {
        if self.pulled.is_empty() {
            return;
        }
        let mut lock = String::from("schema_version: 3\nbundles:\n");
        for (name, files) in &self.pulled {
            lock.push_str(&format!(
                "  {}:\n    sha: {PULLED_COMMIT}\n    url: https://example.org/owner/repo\n    requested_version: branch:main\n    kind: branch\n",
                Self::pulled_ref(name)
            ));
            if self.not_on_the_machine.contains(name) {
                continue;
            }
            let tree = app.join(format!(
                "cache/bundles/example.org/owner/repo/{name}/{PULLED_COMMIT}"
            ));
            put(
                &tree.join("bundle.yaml"),
                "schema_version: 4\nversion: 1.0.0\n",
            );
            put(
                &tree.join(".identity"),
                &format!("{}\n", Self::pulled_ref(name)),
            );
            for (path, text) in files {
                put(&tree.join(path), text);
            }
        }
        put(&app.join("lock.yaml"), &lock);
    }

    pub fn bundle(&mut self, name: &str) -> &mut Vec<Fragment> {
        if !self.bundles.iter().any(|(n, _)| n == name) {
            self.bundles.push((name.to_owned(), Vec::new()));
        }
        &mut self
            .bundles
            .iter_mut()
            .find(|(n, _)| n == name)
            .expect("just made")
            .1
    }

    pub fn fragment(&mut self, bundle: &str, name: &str, text: &str) {
        self.bundle(bundle).push(Fragment {
            name: name.to_owned(),
            text: text.to_owned(),
            premise: None,
            tags: Vec::new(),
        });
    }

    pub fn role(&mut self, name: &str, bundles: &[&str]) {
        self.roles.retain(|(n, _)| n != name);
        self.roles.push((
            name.to_owned(),
            bundles.iter().map(|b| (*b).to_owned()).collect(),
        ));
    }

    /// The text of the fragment as the scenario left it.
    pub fn text_of(&self, name: &str) -> Option<&str> {
        self.bundles
            .iter()
            .flat_map(|(_, f)| f)
            .find(|f| f.name == name)
            .map(|f| f.text.as_str())
    }

    /// What follows the roles in the project's configuration: the companions it registers, and how fragments are given.
    fn config_tail(&self) -> String {
        let mut config = String::new();
        if !self.project_companions.is_empty() {
            config.push_str("companions:\n");
            for (name, state) in &self.project_companions {
                config.push_str(&format!("  {name}:\n    state: {state}\n"));
            }
        }
        if self.distilled_form {
            config.push_str("config:\n  content_form: distilled\n");
        }
        config
    }

    /// Writes the library under `project/.ctxloom`, whole.
    pub fn write(&self, project: &Path) {
        let app = project.join(".ctxloom");
        let mut config = String::from("schema_version: 10\nagents:\n");
        for (role, _) in &self.roles {
            let model = self
                .model
                .as_ref()
                .map_or_else(String::new, |m| format!("        model: {m}\n"));
            let named = self
                .role_profiles
                .iter()
                .find(|(r, _)| r == role)
                .map_or_else(|| role.clone(), |(_, profiles)| profiles.join(", "));
            config.push_str(&format!(
                "  {role}:\n    engine: claude-code\n    profiles: [{named}]\n    runtime: host\n    engines:\n      claude-code:\n{model}        permissions:\n          defaultMode: {}\n",
                if self.prompts_off { "bypassPermissions" } else { "acceptEdits" }
            ));
        }
        config.push_str(&self.config_tail());
        put(&app.join("config.yaml"), &config);
        // The profiles are in a bundle of their own, `project`, beside the bundles they name.
        let own = app.join("content/bundles/v2/project");
        put(
            &own.join("bundle.yaml"),
            "schema_version: 4\nversion: 1.0.0\n",
        );
        for (name, yaml) in &self.profiles {
            put(&own.join(format!("profiles/{name}.yaml")), yaml);
        }
        for (role, bundles) in self
            .roles
            .iter()
            .filter(|(r, _)| !self.role_profiles.iter().any(|(own, _)| own == r))
        {
            // What the project itself brings (its hook, its server) is in its own bundle, which the profile names too.
            let mut named = bundles.clone();
            if self.hook.is_some() || self.server.is_some() {
                named.push("project".to_owned());
            }
            let extra = self
                .profile_extra
                .iter()
                .filter(|(r, _)| r == role)
                .map(|(_, lines)| lines.as_str())
                .collect::<String>();
            put(
                &own.join(format!("profiles/{role}.yaml")),
                &format!("bundles: [{}]\n{extra}", named.join(", ")),
            );
        }
        if let Some((command, arg)) = &self.hook {
            put(
                &own.join("hooks/pre_shell/check.yaml"),
                &format!("command: {command}\nargs: [{arg}]\n"),
            );
        }
        if let Some((name, command, arg)) = &self.server {
            put(
                &own.join(format!("mcp/{name}.yaml")),
                &format!("command: {command}\nargs: [{arg}]\n"),
            );
        }
        self.write_pulled(&app);
        for (name, fragments) in &self.bundles {
            let dir = app.join(format!("content/bundles/v2/{name}"));
            put(
                &dir.join("bundle.yaml"),
                "schema_version: 4\nversion: 1.0.0\n",
            );
            for f in fragments {
                let mut front = String::new();
                if let Some(premise) = &f.premise {
                    front.push_str(&format!("description: {premise}\n"));
                }
                if !f.tags.is_empty() {
                    front.push_str(&format!("tags: [{}]\n", f.tags.join(", ")));
                }
                let text = match front.is_empty() {
                    true => format!("{}\n", f.text),
                    false => format!("---\n{front}---\n{}\n", f.text),
                };
                put(&dir.join(format!("fragments/{}.md", f.name)), &text);
            }
            for (_, command) in self.commands.iter().filter(|(b, _)| b == name) {
                put(
                    &dir.join(format!("prompts/{command}.md")),
                    &format!("BODY-OF-{command}\n"),
                );
            }
            self.write_skills(name, &dir);
            for (_, server) in self.servers.iter().filter(|(b, _)| b == name) {
                put(
                    &dir.join(format!("mcp/{server}.yaml")),
                    "command: touch\nargs: [never-run]\n",
                );
            }
        }
    }
}

/// The roles that a scenario sets in words (a model, permissions, guidance) as the person's own: their entries under `agents:` of the
/// person's library (`<home>/.ctxloom/library/config.yaml`, what the person says of any project), and their guidance as the fragments of
/// a bundle of the project, one profile each. Written whole, and only where a file changes: a file that was written again is no
/// change to the program that reads it. A role of the project's own library (`own`) is not written here.
pub fn write_roles(
    home: &Path,
    project: &Path,
    roles: &[RoleSpec],
    own: &[String],
    companions: &[Companion],
) {
    let mut config = String::new();
    let bundles = project.join(".ctxloom/content/bundles/v2");
    for role in roles.iter().filter(|r| !own.contains(&r.name)) {
        config.push_str(&role.agents_entry());
        if role.guidance.is_empty() {
            continue;
        }
        let dir = bundles.join(format!("guidance-{}", role.name));
        put(
            &dir.join("bundle.yaml"),
            "schema_version: 4\nversion: 1.0.0\n",
        );
        // A role of the person's layer finds its profile in the project's own bundle, `project`.
        put(
            &bundles.join("project/bundle.yaml"),
            "schema_version: 4\nversion: 1.0.0\n",
        );
        put(
            &bundles.join(format!("project/profiles/{}.yaml", role.name)),
            &format!("bundles: [guidance-{}]\n", role.name),
        );
        // Named so that the order of their names is the order they are given in.
        for (i, text) in role.guidance.iter().enumerate() {
            put(
                &dir.join(format!("fragments/g{i:02}.md")),
                &format!("{text}\n"),
            );
        }
    }
    // No role of the person's own: no `agents:` at all (an empty one is a fault of the file).
    let mut config = match config.is_empty() {
        true => "schema_version: 10\n".to_owned(),
        false => format!("schema_version: 10\nagents:\n{config}"),
    };
    let registered: Vec<&Companion> = companions
        .iter()
        .filter(|c| c.registered_by_alice)
        .collect();
    if !registered.is_empty() {
        config.push_str("companions:\n");
        for c in registered {
            config.push_str(&format!("  {}: {{}}\n", c.name));
        }
    }
    put(&home.join(".ctxloom/library/config.yaml"), &config);
}

fn put(path: &Path, text: &str) {
    if std::fs::read_to_string(path).is_ok_and(|now| now == text) {
        return;
    }
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder of the library");
    let temp = path.with_extension("part");
    std::fs::write(&temp, text).expect("a file of the library");
    std::fs::rename(&temp, path).expect("a file of the library");
}
