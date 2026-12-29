//! A project's library as a scenario sets it: bundles of fragments, roles that name them, and what the project brings besides. Written
//! as the files of today's ctxloom (`.ctxloom/config.yaml`, `content/bundles/v2/<bundle>/...`), which ctxloom-next reads; no
//! command writes them, as Alice's editor does not.

use std::path::Path;

use crate::driver::layout::RoleSpec;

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
}

impl Fixture {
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
            for (_, skill) in self.skills.iter().filter(|(b, _)| b == name) {
                put(
                    &dir.join(format!("skills/{skill}/SKILL.md")),
                    &format!("---\nname: {skill}\ndescription: the skill {skill}\n---\nBODY-OF-{skill}\n"),
                );
            }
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
pub fn write_roles(home: &Path, project: &Path, roles: &[RoleSpec], own: &[String]) {
    let mut config = String::new();
    let bundles = project.join(".ctxloom/content/bundles/v2");
    for role in roles
        .iter()
        .filter(|r| !r.is_json_file() && !own.contains(&r.name))
    {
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
    let config = match config.is_empty() {
        true => "schema_version: 10\n".to_owned(),
        false => format!("schema_version: 10\nagents:\n{config}"),
    };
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
