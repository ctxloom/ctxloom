//! In-memory ports for this crate's tests: a store that remembers what it was
//! asked to deliver, and an engine that claims one file per kind.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use library_application::fakes::{Mem, Setup as LibrarySetup};
use surface_ports::{
    Claim, Delivered, EngineSurfaces, HookCodec, HookEvent, HookResponse, Inputs, Inspected, Json,
    Kind, Planned, Registry, Released, SurfaceError, SurfaceStore, Wiring,
};

use crate::Setup;

/// What a store holds: the claims of each (engine, kind), and the files.
#[derive(Default)]
pub(crate) struct State {
    pub claims: BTreeMap<(String, Kind), Vec<Claim>>,
    pub files: BTreeMap<String, Vec<u8>>,
    pub targets: BTreeMap<String, Inspected>,
    pub refuse_path: Option<String>,
    /// A path `read_absolute` fails on.
    pub unreadable: Option<String>,
    pub log: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Store(pub Mutex<State>);

impl Store {
    pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }
}

impl SurfaceStore for Store {
    fn deliver(
        &self,
        target: &str,
        engine: &str,
        kind: Kind,
        claims: &[Claim],
        dry: bool,
    ) -> Result<Delivered, SurfaceError> {
        let mut state = self.state();
        state
            .log
            .push(format!("deliver {engine} {} dry={dry}", kind.name()));
        if let Some(path) = &state.refuse_path {
            if claims.iter().any(|c| c.path() == path) {
                return Err(SurfaceError::Refused {
                    file: path.clone(),
                    reason: "refused".into(),
                });
            }
        }
        let changed = state
            .claims
            .get(&(engine.to_string(), kind))
            .map(Vec::as_slice)
            != Some(claims);
        if !dry {
            if claims.is_empty() {
                state.claims.remove(&(engine.to_string(), kind));
            } else {
                state
                    .claims
                    .insert((engine.to_string(), kind), claims.to_vec());
            }
            for claim in claims {
                state
                    .files
                    .insert(format!("{target}/{}", claim.path()), Vec::new());
            }
        }
        Ok(Delivered {
            files: claims.iter().map(|c| c.path().to_string()).collect(),
            left: Vec::new(),
            changed,
        })
    }

    fn release(
        &self,
        _target: &str,
        engine: &str,
        kind: Kind,
        dry: bool,
    ) -> Result<Released, SurfaceError> {
        let mut state = self.state();
        state
            .log
            .push(format!("release {engine} {} dry={dry}", kind.name()));
        let had = state.claims.contains_key(&(engine.to_string(), kind));
        if !dry {
            state.claims.remove(&(engine.to_string(), kind));
        }
        Ok(Released {
            files: Vec::new(),
            changed: had,
        })
    }

    fn claimed(&self, _target: &str, engine: &str) -> Result<Vec<Kind>, SurfaceError> {
        Ok(self
            .state()
            .claims
            .keys()
            .filter(|(e, _)| e == engine)
            .map(|(_, k)| *k)
            .collect())
    }

    fn read(&self, target: &str, rel: &str) -> Result<Option<Vec<u8>>, SurfaceError> {
        Ok(self.state().files.get(&format!("{target}/{rel}")).cloned())
    }

    fn read_absolute(&self, path: &str) -> Result<Option<Vec<u8>>, SurfaceError> {
        if self.state().unreadable.as_deref() == Some(path) {
            return Err(SurfaceError::Io {
                file: path.to_string(),
                detail: "Is a directory".to_string(),
            });
        }
        Ok(self.state().files.get(path).cloned())
    }

    fn inspect(&self, target: &str) -> Result<Inspected, SurfaceError> {
        Ok(self
            .state()
            .targets
            .get(target)
            .copied()
            .unwrap_or(Inspected::Directory))
    }
}

/// A hook wire of its own: `{"event": ..., "skill": ...}` in, `{...}` out.
pub(crate) struct Wire;

impl HookCodec for Wire {
    fn decode(&self, event: &str, payload: &str) -> Result<HookEvent, SurfaceError> {
        let doc = Json::parse(payload).map_err(|detail| SurfaceError::Payload {
            engine: "fake".into(),
            detail,
        })?;
        let text = |k: &str| {
            doc.get(k)
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_string()
        };
        Ok(HookEvent {
            event: event.to_string(),
            skill: text("skill"),
            transcript: text("transcript"),
            native_session: text("session"),
            prompt: text("prompt"),
            ..HookEvent::default()
        })
    }

    fn encode(&self, _event: &str, r: &HookResponse) -> Result<String, SurfaceError> {
        let block = match r.block {
            true => format!(";block={}", r.reason),
            false => String::new(),
        };
        Ok(format!(
            "context={};notice={}{block}\n",
            r.context, r.notice
        ))
    }

    fn unified_event(&self, native: &str) -> String {
        match native {
            "SessionStart" => "session_start",
            "UserPromptSubmit" => "turn_start",
            "PostToolUse" => "post_tool",
            "Stop" => "turn_end",
            other => other,
        }
        .to_string()
    }

    fn invoked_skills(&self, transcript: &str) -> Vec<String> {
        transcript.lines().map(str::to_string).collect()
    }
}

/// An engine that claims `<name>/<kind>` for each kind it carries.
pub(crate) struct Engine {
    pub name: &'static str,
    pub kinds: Vec<Kind>,
    pub wire: Wire,
    pub rides_launch: bool,
    /// The kinds besides the context its launch carries itself.
    pub launch_kinds: Vec<Kind>,
    /// The hook events it has no native form for, with their reasons.
    pub hook_losses: Vec<(String, String)>,
}

impl Engine {
    pub fn all(name: &'static str) -> Engine {
        Engine {
            name,
            kinds: Kind::ALL.to_vec(),
            wire: Wire,
            rides_launch: false,
            launch_kinds: Vec::new(),
            hook_losses: Vec::new(),
        }
    }
}

impl EngineSurfaces for Engine {
    fn name(&self) -> &str {
        self.name
    }

    fn carries(&self, kind: Kind) -> bool {
        self.kinds.contains(&kind)
    }

    fn context_rides_launch(&self) -> bool {
        self.rides_launch
    }

    fn rides_launch(&self, kind: Kind) -> bool {
        self.launch_kinds.contains(&kind) || (kind == Kind::Context && self.rides_launch)
    }

    fn hook_losses(&self) -> Vec<(String, String)> {
        self.hook_losses.clone()
    }

    fn plan(&self, kind: Kind, inputs: &Inputs) -> Result<Planned, SurfaceError> {
        let path = if kind == Kind::Context {
            inputs
                .context_file
                .clone()
                .unwrap_or_else(|| format!("{}.md", self.name))
        } else {
            format!("{}/{}", self.name, kind.name())
        };
        // A kind with nothing to say claims nothing, as claude's do.
        let empty = match kind {
            Kind::Mcp => inputs.mcp.is_empty(),
            Kind::Hooks => inputs.hooks.is_empty(),
            Kind::Settings => !inputs.statusline && inputs.deny_tools.is_empty(),
            Kind::Commands => inputs.commands.is_empty(),
            Kind::Skills => inputs.skills.is_empty(),
            _ => false,
        };
        let mut planned = Planned::default();
        if !empty {
            let text = match kind {
                Kind::Context => inputs.context.clone(),
                _ => kind.name().to_string(),
            };
            planned.claims.push(Claim::Section { path, text });
        }
        Ok(planned)
    }

    fn wiring(&self, _store: &dyn SurfaceStore, _target: &str) -> Result<Wiring, SurfaceError> {
        Ok(Wiring::default())
    }

    fn codec(&self) -> &dyn HookCodec {
        &self.wire
    }
}

pub(crate) const CONFIG: &str = "schema_version: 8\nagents:\n  default:\n    engine: mock\n    profiles: [dev]\ndefault_agent: default\n";

/// Bundles `demo` (a fragment, a command, a skill pair, an MCP server) and
/// `project` (the profile `dev`).
pub(crate) fn bundles() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    vec![
        (
            "demo",
            vec![
                ("bundle.yaml", "schema_version: 4\nversion: 1.0.0\n"),
                ("fragments/testing.md", "FRAGMENT-BODY-testing"),
                (
                    "prompts/example.md",
                    "---\ndescription: Example\n---\nEXAMPLE-BODY",
                ),
                ("mcp/tool.yaml", "command: tool-cmd\n"),
                ("mcp/ctxloom.yaml", "served_by: session-endpoint\n"),
                (
                    "skills/admit/SKILL.md",
                    "---\nname: admit\ndescription: Admit.\n---\nA\n",
                ),
                (
                    "skills/admit/.meta.yaml",
                    "tags: [ctxloom:link_id=nightly]\n",
                ),
                (
                    "skills/unattended/SKILL.md",
                    "---\nname: unattended\ndescription: Work.\n---\nB\n",
                ),
                (
                    "skills/unattended/.meta.yaml",
                    "tags: [ctxloom:link_id=nightly]\n",
                ),
            ],
        ),
        (
            "project",
            vec![
                ("bundle.yaml", "schema_version: 4\nversion: 1.0.0\n"),
                ("profiles/dev.yaml", "bundles: [demo]\n"),
                ("profiles/broken.yaml", "bundles: [absent]\n"),
            ],
        ),
    ]
}

/// The hooks' library reads as the daemon answers them (library-api's
/// reads over the library, degraded, under a project's parent).
pub(crate) struct DaemonReads(pub library_application::Library);

const PARENT: &str = "projects/calm-otter";

fn degraded() -> client_args::Flags {
    client_args::Flags {
        degraded: true,
        ..client_args::Flags::default()
    }
}

impl crate::HookLibrary for DaemonReads {
    fn agents_and_profiles(&self) -> Option<(bool, bool)> {
        let agents =
            library_api::reads::list_agents(&self.0, &degraded(), PARENT, &Default::default())
                .result
                .ok()?;
        let profiles =
            library_api::reads::list_profiles(&self.0, &degraded(), PARENT, &Default::default())
                .result
                .ok()?;
        Some((!agents.agents.is_empty(), !profiles.profiles.is_empty()))
    }

    fn skills(&self) -> Option<Vec<crate::HookSkill>> {
        let listed =
            library_api::reads::list_skills(&self.0, &degraded(), PARENT, &Default::default())
                .result
                .ok()?;
        Some(crate::hook_skills(&listed))
    }
}

pub(crate) struct World {
    pub setup: Setup,
    pub store: Arc<Store>,
    pub mem: Arc<Mem>,
}

/// The use cases over a library of `bundles()` and `config`, with the engines
/// `claude-code` (every kind) and `mock` (context only).
pub(crate) fn world(config: &'static str) -> World {
    world_of(
        config,
        bundles(),
        vec![
            Box::new(Engine::all("claude-code")),
            Box::new(Engine {
                name: "mock",
                kinds: vec![Kind::Context],
                wire: Wire,
                rides_launch: false,
                launch_kinds: Vec::new(),
                hook_losses: Vec::new(),
            }),
        ],
    )
}

/// The same over bundles and engines of the test's own.
pub(crate) fn world_of(
    config: &'static str,
    owned: Vec<(&'static str, Vec<(&'static str, &'static str)>)>,
    engines: Vec<Box<dyn EngineSurfaces>>,
) -> World {
    let trees: Vec<(&str, Vec<(&str, &str)>)> = owned;
    let slices: Vec<(&str, &[(&str, &str)])> =
        trees.iter().map(|(n, f)| (*n, f.as_slice())).collect();
    let layers = [config];
    let (library, mem) = LibrarySetup {
        bundles: &slices,
        layers: &layers,
        ..LibrarySetup::default()
    }
    .fixture();
    let store = Arc::new(Store::default());
    let engines = Registry::new(engines);
    // The hooks' reads, answered as the daemon answers them (O3), over the
    // same bundles and config.
    let (read, _) = LibrarySetup {
        bundles: &slices,
        layers: &layers,
        ..LibrarySetup::default()
    }
    .fixture();
    let setup = Setup::new(library, engines, store.clone(), "/p", "/p")
        .with_hook_library(Box::new(DaemonReads(read)));
    World { setup, store, mem }
}

/// Each acknowledgement a fake inbox recorded: its ids and its wake.
pub(crate) type Deliveries = std::sync::Arc<std::sync::Mutex<Vec<(Vec<String>, String)>>>;

/// Each call a hook made: its hook, deliveries and budget.
pub(crate) type Asked = Arc<std::sync::Mutex<Vec<(String, Vec<String>, usize)>>>;

/// A daemon as a hook's one call reaches it (`DeliverHookContext`): the
/// session's pending messages, unless the daemon did not answer (`None`),
/// OFFERED (nothing marked), then `owed`, joined within the budget, as the
/// daemon joins them; and each ack recorded in `delivered` (refused when
/// `refusing`: nothing recorded).
#[derive(Default)]
pub(crate) struct Inbox {
    pub(crate) pending: std::sync::Mutex<Option<Vec<crate::HookMessage>>>,
    /// Each ack received, as the daemon recorded it.
    pub(crate) delivered: Deliveries,
    pub(crate) refusing: bool,
    /// What the session is owed (U13).
    pub(crate) owed: String,
    /// Each call's hook, deliveries and budget, in order.
    pub(crate) asked: Asked,
}

impl crate::HookContexts for Inbox {
    fn hook_context(
        &self,
        hook: &str,
        deliveries: &[&str],
        _wake: &str,
        budget: usize,
    ) -> Result<crate::HookCarried, crate::Unanswered> {
        self.asked.lock().unwrap().push((
            hook.to_string(),
            deliveries.iter().map(ToString::to_string).collect(),
            budget,
        ));
        let pending = self
            .pending
            .lock()
            .unwrap()
            .clone()
            .ok_or(crate::Unanswered)?;
        let offered = crate::messages_context(&pending, deliveries, "amber-quiet-heron", budget);
        Ok(crate::HookCarried {
            context: crate::compose_context(&[&offered.context, &self.owed]),
            offered: offered.ids,
        })
    }

    fn acknowledge(&self, offered: &hook_relay::Offered) -> bool {
        if self.refusing {
            return false;
        }
        self.delivered
            .lock()
            .unwrap()
            .push((offered.ids.clone(), offered.wake.clone()));
        true
    }
}
