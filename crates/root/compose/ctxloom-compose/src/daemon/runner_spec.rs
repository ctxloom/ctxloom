//! The engine's child spec ([`ChildSpec`]) as the runner protocol carries it
//! in a launch context, and back. Each choice the wire leaves unspecified
//! reads as the safe one: a permission ask refused, the session's own home,
//! the engine's built-in credential.

use std::time::Duration;

use daemon_proto::google::protobuf::Duration as WireDuration;
use daemon_proto::runner as v1;
use run_ports::{AuthSetting, ChildPermissions, ChildSpec, EngineSettings, Launch, SessionHome};

/// The launch context a runner the daemon spawned is offered for the
/// incarnation `launch` names: the engine's launch and the child spec it
/// starts, restarts and resumes the engine from, driven, and the `outage`
/// settings the runner meets the daemon's absence by. Its grant, restart
/// policy and paths are absent, so each reads as its default. An error is the launch not reading as the runner package's.
pub fn launch_context_wire(
    launch: &Launch,
    spec: &ChildSpec,
    outage: runner_core::Outage,
) -> Result<v1::LaunchContext, daemon_proto::Lifted> {
    let wire = daemon_api_contract::launch::to_wire(launch);
    Ok(v1::LaunchContext {
        incarnation: launch.at.incarnation.to_string(),
        run_root: launch.at.run.clone(),
        face: v1::Face::Driven.into(),
        launch: Some(daemon_proto::lift(&wire)?),
        child: Some(child_spec_wire(spec)),
        outage: Some(v1::OutageSettings {
            notice_after: Some(duration_wire(outage.notice_after)),
            grace: Some(duration_wire(outage.grace)),
        }),
        ..v1::LaunchContext::default()
    })
}

fn duration_wire(of: std::time::Duration) -> daemon_proto::google::protobuf::Duration {
    daemon_proto::google::protobuf::Duration {
        seconds: i64::try_from(of.as_secs()).unwrap_or(i64::MAX),
        nanos: i32::try_from(of.subsec_nanos()).unwrap_or(0),
    }
}

/// `spec` on the wire.
pub fn child_spec_wire(spec: &ChildSpec) -> v1::ChildSpec {
    v1::ChildSpec {
        home: spec.home.clone(),
        context_path: spec.context_path.clone(),
        env: spec.env.clone().into_iter().collect(),
        user_home: spec.user_home.clone(),
        cwd: spec.cwd.clone(),
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        settings: Some(settings_wire(&spec.settings)),
        resume: spec.resume.clone(),
        session_id: spec.session_id.clone(),
        permissions: match spec.permissions {
            ChildPermissions::Refuse => v1::ChildPermissions::Refuse,
            ChildPermissions::Allow => v1::ChildPermissions::Allow,
        }
        .into(),
    }
}

/// The child spec `wire` carries.
pub fn child_spec_of(wire: v1::ChildSpec) -> ChildSpec {
    let permissions = match wire.permissions() {
        v1::ChildPermissions::Allow => ChildPermissions::Allow,
        v1::ChildPermissions::Refuse | v1::ChildPermissions::Unspecified => {
            ChildPermissions::Refuse
        }
    };
    ChildSpec {
        home: wire.home,
        context_path: wire.context_path,
        env: wire.env.into_iter().collect(),
        user_home: wire.user_home,
        cwd: wire.cwd,
        model: wire.model,
        effort: wire.effort,
        settings: wire.settings.map(settings_of).unwrap_or_default(),
        resume: wire.resume,
        session_id: wire.session_id,
        permissions,
    }
}

fn settings_wire(settings: &EngineSettings) -> v1::EngineSettings {
    use v1::engine_auth::Source;
    let source = match &settings.auth {
        AuthSetting::Builtin => Source::Builtin(v1::AuthBuiltin {}),
        AuthSetting::None => Source::None(v1::AuthNone {}),
        AuthSetting::Login => Source::Login(v1::AuthLogin {}),
        AuthSetting::Source { env, file } => Source::Named(v1::AuthNamed {
            env: env.clone(),
            file: file.clone(),
        }),
    };
    v1::EngineSettings {
        command: settings.command.clone(),
        session_home: match settings.session_home {
            SessionHome::Session => v1::SessionHome::Session,
            SessionHome::Host => v1::SessionHome::Host,
        }
        .into(),
        auth: Some(v1::EngineAuth {
            source: Some(source),
        }),
        env: settings.env.iter().map(env_template::Entry::line).collect(),
        approval_timeout: Some(WireDuration {
            seconds: i64::try_from(settings.approval_timeout.as_secs()).unwrap_or(i64::MAX),
            nanos: i32::try_from(settings.approval_timeout.subsec_nanos()).unwrap_or(0),
        }),
        host_ports: settings.host_ports.iter().map(|&p| u32::from(p)).collect(),
    }
}

fn settings_of(wire: v1::EngineSettings) -> EngineSettings {
    use v1::engine_auth::Source;
    let session_home = match wire.session_home() {
        v1::SessionHome::Host => SessionHome::Host,
        v1::SessionHome::Session | v1::SessionHome::Unspecified => SessionHome::Session,
    };
    let auth = match wire.auth.and_then(|auth| auth.source) {
        Some(Source::None(_)) => AuthSetting::None,
        Some(Source::Login(_)) => AuthSetting::Login,
        Some(Source::Named(named)) => AuthSetting::Source {
            env: named.env,
            file: named.file,
        },
        Some(Source::Builtin(_)) | None => AuthSetting::Builtin,
    };
    let defaults = EngineSettings::default();
    EngineSettings {
        command: wire.command,
        session_home,
        auth,
        // Every line on the wire was written by `Entry::line`.
        env: wire
            .env
            .iter()
            .filter_map(|line| env_template::Entry::of_line(line))
            .collect(),
        approval_timeout: wire
            .approval_timeout
            .map_or(defaults.approval_timeout, |d| {
                Duration::new(
                    u64::try_from(d.seconds).unwrap_or(0),
                    u32::try_from(d.nanos).unwrap_or(0),
                )
            }),
        host_ports: wire
            .host_ports
            .iter()
            .filter_map(|&p| u16::try_from(p).ok())
            .collect(),
    }
}

#[cfg(test)]
#[path = "runner_spec.test.rs"]
mod tests;
