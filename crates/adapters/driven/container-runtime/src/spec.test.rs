//! The spec builder: every container ctxloom creates is a `ContainerSpec`,
//! rendered by one function and judged by `validate` against an allow list of
//! exact token forms. The first tests are the usage examples; the refusals
//! follow.

use std::path::Path;

use isolation_ports::{Chosen, LayerMounts, Mask, MaskShape, ProjectMaps, Protected};

use super::*;

const HOME: &str = "/home/u/.ctxloom";
const PROBE: &str = "/home/u/.ctxloom/daemon/probe/abc123";

fn probe_dir() -> ProbeDir {
    ProbeDir::under(Path::new(HOME), "abc123").expect("a plain token")
}

fn check_probe(cli: Cli, ownership: Ownership) -> ContainerSpec {
    ContainerSpec::check_probe(CheckProbe {
        cli,
        ownership,
        user: Ids {
            uid: 1000,
            gid: 1000,
        },
        selinux_enforcing: false,
        home: HOME.to_string(),
        name: "ctxloom-probe-abc123".to_string(),
        image: "ctxloom-agent-base:latest".to_string(),
        probe: probe_dir(),
    })
}

fn chosen() -> Chosen {
    Chosen {
        maps: ProjectMaps::empty(),
        layers: LayerMounts::empty(),
    }
}

fn argv_of(spec: &ContainerSpec) -> Vec<String> {
    spec.argv(Flavour::Linux).as_slice().to_vec()
}

/// `argv` with `extra` inserted right after `create`.
fn with_flag(argv: &[String], extra: &[&str]) -> Vec<String> {
    let mut out = vec![argv[0].clone()];
    out.extend(extra.iter().map(ToString::to_string));
    out.extend(argv[1..].iter().cloned());
    out
}

/// `argv` with `extra` inserted after the mounts, right before the image: a
/// mask lies over a mount and is listed after it.
fn with_late_flag(argv: &[String], extra: &[&str]) -> Vec<String> {
    let image = argv
        .iter()
        .position(|w| w == "ctxloom-agent-base:latest")
        .expect("the image");
    let mut out = argv[..image].to_vec();
    out.extend(extra.iter().map(ToString::to_string));
    out.extend(argv[image..].iter().cloned());
    out
}

fn refused(spec: &ContainerSpec, argv: &[String], protected: &Protected) -> Violation {
    spec.validate_argv(argv, &chosen(), protected)
        .expect_err("the argv is refused")
}

/// The rootless podman check-probe renders to this exact argv (no pull, caps dropped, keep-
/// id, pasta network, one probe bind) and passes validation.
#[test]
fn the_argv_golden_of_a_podman_rootless_check_probe() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    assert_eq!(
        argv_of(&spec).join(" "),
        format!(
            "create --pull=never --init --name ctxloom-probe-abc123 --label ctxloom.home={HOME} \
             --cap-drop=ALL --security-opt no-new-privileges --userns=keep-id --user 1000:1000 \
             -w /probe --network pasta --mount type=bind,src={PROBE},dst=/probe \
             ctxloom-agent-base:latest /bin/sh -c echo ok > /probe/marker"
        )
    );
    assert_eq!(spec.validate(&chosen(), &Protected::empty()), Ok(()));
}

/// The rootful docker check-probe renders without keep-id or a network flag and passes
/// validation.
#[test]
fn the_argv_golden_of_a_docker_rootful_check_probe_has_no_keep_id() {
    let spec = check_probe(Cli::Docker, Ownership::Rootful);
    assert_eq!(
        argv_of(&spec).join(" "),
        format!(
            "create --pull=never --init --name ctxloom-probe-abc123 --label ctxloom.home={HOME} \
             --cap-drop=ALL --security-opt no-new-privileges --user 1000:1000 \
             -w /probe --mount type=bind,src={PROBE},dst=/probe \
             ctxloom-agent-base:latest /bin/sh -c echo ok > /probe/marker"
        )
    );
    assert_eq!(spec.validate(&chosen(), &Protected::empty()), Ok(()));
}

/// label=disable is added only on an SELinux-enforcing host, and on any other host that
/// option is refused.
#[test]
fn an_selinux_enforcing_host_adds_label_disable_and_no_other_host_does() {
    let mut probe = CheckProbe {
        cli: Cli::Podman,
        ownership: Ownership::Rootless,
        user: Ids {
            uid: 1000,
            gid: 1000,
        },
        selinux_enforcing: true,
        home: HOME.to_string(),
        name: "ctxloom-probe-abc123".to_string(),
        image: "ctxloom-agent-base:latest".to_string(),
        probe: probe_dir(),
    };
    let labelled = ContainerSpec::check_probe(probe.clone());
    assert!(argv_of(&labelled)
        .join(" ")
        .contains("--security-opt label=disable"));
    assert_eq!(labelled.validate(&chosen(), &Protected::empty()), Ok(()));
    probe.selinux_enforcing = false;
    let plain = check_probe(Cli::Podman, Ownership::Rootless);
    let argv = with_flag(&argv_of(&plain), &["--security-opt", "label=disable"]);
    assert_eq!(
        refused(&plain, &argv, &Protected::empty()).token,
        "label=disable"
    );
}

/// validate takes the chosen mounts and protected set and returns Result<(), Violation>,
/// pinning its signature.
#[test]
fn validate_has_its_final_signature_in_s2() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    let result: Result<(), Violation> = spec.validate(
        &Chosen {
            maps: ProjectMaps::empty(),
            layers: LayerMounts::empty(),
        },
        &Protected::empty(),
    );
    assert_eq!(result, Ok(()));
}

/// A bind mount of anything other than the probe directory is refused as not chosen.
#[test]
fn a_bind_that_is_not_the_probe_directory_is_refused_while_the_lists_are_empty() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    let argv = with_flag(
        &argv_of(&spec),
        &["--mount", "type=bind,src=/home/u/project,dst=/work"],
    );
    let found = refused(&spec, &argv, &Protected::empty());
    assert_eq!(found.token, "type=bind,src=/home/u/project,dst=/work");
    assert_eq!(found.why, Why::BindNotChosen);
}

/// A flag outside the allow list is refused with the not-contained code, naming the flag.
#[test]
fn the_unknown_flag_is_refused() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    let argv = with_flag(&argv_of(&spec), &["--frobnicate"]);
    let found = refused(&spec, &argv, &Protected::empty());
    assert_eq!(found.token, "--frobnicate");
    assert_eq!(found.why, Why::FlagNotAllowed);
    assert_eq!(found.code(), "container-runtime-spec-not-contained");
}

/// Every privilege-widening flag (privileged, added capabilities, devices, host namespaces,
/// extra mounts, unconfined security options) is refused.
#[test]
fn every_flag_that_would_widen_a_container_is_refused() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    let base = argv_of(&spec);
    let widening: &[&[&str]] = &[
        &["--privileged"],
        &["--cap-add", "SYS_ADMIN"],
        &["--cap-add=ALL"],
        &["--device", "/dev/fuse"],
        &["--pid", "host"],
        &["--pid=host"],
        &["--ipc=host"],
        &["--uts=host"],
        &["--network", "host"],
        &["--network=host"],
        &["--userns=host"],
        &["--cgroupns=host"],
        &["--sysctl", "net.ipv4.ip_forward=1"],
        &["--group-add", "wheel"],
        &["--volumes-from", "other"],
        &["-v", "/:/host"],
        &["--volume", "/:/host"],
        &[
            "--mount",
            "type=bind,src=/,dst=/host,bind-propagation=rshared",
        ],
        &["--mount", "type=volume,src=v,dst=/v"],
        &["--security-opt", "seccomp=unconfined"],
        &["--security-opt", "apparmor=unconfined"],
        &["--security-opt", "unmask=ALL"],
        &["--security-opt", "label=type:spc_t"],
    ];
    for extra in widening {
        let argv = with_flag(&base, extra);
        let found = spec
            .validate_argv(&argv, &chosen(), &Protected::empty())
            .expect_err(&format!("{extra:?} is refused"));
        assert_eq!(found.code(), "container-runtime-spec-not-contained");
        assert!(
            extra.iter().any(|w| *w == found.token),
            "{extra:?}: {found:?}"
        );
    }
}

/// An argv missing a required flag (caps dropped, no-new-privileges, user, pull never) is
/// refused, naming the missing flag.
#[test]
fn an_argv_missing_a_root_flag_is_refused_naming_it() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    let base = argv_of(&spec);
    let drops: &[(&[&str], &str)] = &[
        (&["--cap-drop=ALL"], "--cap-drop=ALL"),
        (
            &["--security-opt", "no-new-privileges"],
            "no-new-privileges",
        ),
        (&["--user", "1000:1000"], "--user"),
        (&["--pull=never"], "--pull=never"),
    ];
    for (drop, name) in drops {
        let mut argv = base.clone();
        let at = argv
            .windows(drop.len())
            .position(|w| w.iter().map(String::as_str).eq(drop.iter().copied()))
            .expect("present");
        argv.drain(at..at + drop.len());
        let found = refused(&spec, &argv, &Protected::empty());
        assert_eq!(
            (found.token.as_str(), found.why),
            (*name, Why::RootFlagMissing)
        );
    }
}

/// A rootful container must run as a numeric non-root user: root, zero ids and names are
/// refused, while rootless may map uid 0.
#[test]
fn a_rootful_spec_with_user_zero_or_a_name_is_refused() {
    let spec = check_probe(Cli::Docker, Ownership::Rootful);
    let base = argv_of(&spec);
    for user in ["0:0", "0:1000", "1000:0", "root", "root:root", "1000"] {
        let argv: Vec<String> = base
            .iter()
            .map(|w| {
                if w == "1000:1000" {
                    user.to_string()
                } else {
                    w.clone()
                }
            })
            .collect();
        let found = refused(&spec, &argv, &Protected::empty());
        assert_eq!(found.why, Why::UserNotNumericNonRoot, "{user}");
    }
    let mut zero = CheckProbe {
        cli: Cli::Docker,
        ownership: Ownership::Rootful,
        user: Ids { uid: 0, gid: 0 },
        selinux_enforcing: false,
        home: HOME.to_string(),
        name: "n".to_string(),
        image: "i".to_string(),
        probe: probe_dir(),
    };
    let spec = ContainerSpec::check_probe(zero.clone());
    assert_eq!(
        spec.validate(&chosen(), &Protected::empty())
            .expect_err("root")
            .why,
        Why::UserNotNumericNonRoot
    );
    zero.ownership = Ownership::Rootless;
    zero.cli = Cli::Podman;
    assert_eq!(
        ContainerSpec::check_probe(zero).validate(&chosen(), &Protected::empty()),
        Ok(())
    );
}

/// A podman tmpfs mask without notmpcopyup is refused, since podman would copy the image's
/// directory up and show it under the mask.
#[test]
fn a_podman_tmpfs_without_notmpcopyup_is_refused() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    let protected = Protected {
        masks: vec![Mask {
            dst: "/probe/sessions".to_string(),
            shape: MaskShape::Dir,
        }],
        ..Protected::empty()
    };
    let bare = with_late_flag(
        &argv_of(&spec),
        &["--mount", "type=tmpfs,dst=/probe/sessions"],
    );
    let found = refused(&spec, &bare, &protected);
    assert_eq!(found.token, "type=tmpfs,dst=/probe/sessions");
    assert_eq!(found.why, Why::TmpfsCopyUp);
    let good = with_late_flag(
        &argv_of(&spec),
        &["--mount", "type=tmpfs,dst=/probe/sessions,notmpcopyup"],
    );
    assert_eq!(spec.validate_argv(&good, &chosen(), &protected), Ok(()));
}

/// On docker a directory mask is a read-only tmpfs; a writable one, or a tmpfs the plan does
/// not call for, is refused.
#[test]
fn a_docker_directory_mask_tmpfs_is_read_only_and_never_a_tmpfs_beyond_the_plan() {
    let spec = check_probe(Cli::Docker, Ownership::Rootful);
    let protected = Protected {
        masks: vec![Mask {
            dst: "/probe/sessions".to_string(),
            shape: MaskShape::Dir,
        }],
        ..Protected::empty()
    };
    let writable = with_late_flag(
        &argv_of(&spec),
        &["--mount", "type=tmpfs,dst=/probe/sessions"],
    );
    assert_eq!(
        refused(&spec, &writable, &protected).why,
        Why::TmpfsWritable
    );
    let readonly = with_late_flag(
        &argv_of(&spec),
        &["--mount", "type=tmpfs,dst=/probe/sessions,readonly"],
    );
    assert_eq!(spec.validate_argv(&readonly, &chosen(), &protected), Ok(()));
    let elsewhere = with_late_flag(
        &argv_of(&spec),
        &["--mount", "type=tmpfs,dst=/tmp/x,readonly"],
    );
    assert_eq!(
        refused(&spec, &elsewhere, &protected).why,
        Why::TmpfsNotPlanned
    );
}

/// The security-opt mask option is refused on docker, and on podman must list exactly the
/// plan's masks in order.
#[test]
fn a_mask_option_on_docker_is_refused_and_on_podman_must_equal_the_plans_masks() {
    let protected = Protected {
        masks: vec![
            Mask {
                dst: "/h/a".to_string(),
                shape: MaskShape::File,
            },
            Mask {
                dst: "/h/keys".to_string(),
                shape: MaskShape::Dir,
            },
        ],
        ..Protected::empty()
    };
    let docker = check_probe(Cli::Docker, Ownership::Rootful);
    let argv = with_flag(&argv_of(&docker), &["--security-opt", "mask=/h/a:/h/keys"]);
    assert_eq!(refused(&docker, &argv, &protected).why, Why::MaskOnDocker);

    let podman = check_probe(Cli::Podman, Ownership::Rootless);
    let exact = with_flag(&argv_of(&podman), &["--security-opt", "mask=/h/a:/h/keys"]);
    assert_eq!(podman.validate_argv(&exact, &chosen(), &protected), Ok(()));
    for other in [
        "mask=/h/a",
        "mask=/h/keys:/h/a",
        "mask=/h/a:/h/keys:/etc",
        "mask=/etc",
    ] {
        let argv = with_flag(&argv_of(&podman), &["--security-opt", other]);
        assert_eq!(
            refused(&podman, &argv, &protected).why,
            Why::MaskNotThePlans,
            "{other}"
        );
    }
}

/// Only the allowed security options pass; unmask, seccomp, apparmor, systempaths and other
/// values are refused.
#[test]
fn an_unmask_or_any_other_security_opt_value_is_refused() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    for value in [
        "unmask=/proc/*",
        "seccomp=x.json",
        "apparmor=x",
        "systempaths=unconfined",
        "label=level:s0",
        "no-new-privileges=false",
    ] {
        let argv = with_flag(&argv_of(&spec), &["--security-opt", value]);
        let found = refused(&spec, &argv, &Protected::empty());
        assert_eq!(found.token, value);
        assert_eq!(found.why, Why::SecurityOptNotAllowed);
    }
}

/// Two mounts at one destination are refused, so a later mount cannot silently replace an
/// earlier one.
#[test]
fn a_destination_is_mounted_once() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    let argv = with_flag(
        &argv_of(&spec),
        &["--mount", &format!("type=bind,src={PROBE},dst=/probe")],
    );
    assert_eq!(
        refused(&spec, &argv, &Protected::empty()).why,
        Why::DestinationTwice
    );
}

/// An env entry may only name a variable; one carrying a value is refused, and the error does
/// not echo the value.
#[test]
fn an_env_entry_names_a_variable_and_never_carries_its_value() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    let named = with_flag(&argv_of(&spec), &["-e", "CTXLOOM_RUN"]);
    assert_eq!(
        spec.validate_argv(&named, &chosen(), &Protected::empty()),
        Ok(())
    );
    let valued = with_flag(&argv_of(&spec), &["-e", "TOKEN=secret"]);
    let found = refused(&spec, &valued, &Protected::empty());
    assert_eq!(found.why, Why::EnvCarriesValue);
    assert!(!found.to_string().contains("secret"), "{found}");
}

/// Labels outside the three ctxloom keys are refused.
#[test]
fn a_label_outside_the_three_keys_is_refused() {
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    let argv = with_flag(&argv_of(&spec), &["--label", "other.key=v"]);
    assert_eq!(
        refused(&spec, &argv, &Protected::empty()).why,
        Why::LabelKey
    );
}

/// The probe mount is of the probe kind and is the only mount; probe directory tokens
/// containing separators, dots or odd characters are rejected.
#[test]
fn a_probe_mount_is_kind_probe_and_nothing_else() {
    let home = Path::new(HOME);
    let dir = ProbeDir::under(home, "abc123").expect("plain");
    assert_eq!(dir.host(), Path::new(PROBE));
    assert_eq!(Mount::Probe(dir).kind(), MountKind::Probe);
    for token in ["", ".", "..", "a/b", "../x", "/abs", "a b", "A;rm"] {
        assert!(ProbeDir::under(home, token).is_none(), "{token:?}");
    }
    let spec = check_probe(Cli::Podman, Ownership::Rootless);
    let kinds: Vec<MountKind> = spec.mounts().iter().map(Mount::kind).collect();
    assert_eq!(kinds, [MountKind::Probe]);
}

/// For every cli and ownership combination, the argv a spec renders is accepted when parsed
/// back, so the two judgements agree.
#[test]
fn the_rendered_argv_is_judged_again_after_the_spec_is() {
    // A spec that is itself contained renders an argv that parses clean: the
    // two judgements agree on every spec the builder can make.
    for (cli, ownership) in [
        (Cli::Podman, Ownership::Rootless),
        (Cli::Podman, Ownership::Rootful),
        (Cli::Docker, Ownership::Rootful),
        (Cli::Docker, Ownership::Rootless),
    ] {
        let spec = check_probe(cli, ownership);
        assert_eq!(
            spec.validate_argv(&argv_of(&spec), &chosen(), &Protected::empty()),
            Ok(()),
            "{cli:?} {ownership:?}"
        );
        assert_eq!(spec.validate(&chosen(), &Protected::empty()), Ok(()));
    }
}

/// A violation carries the not-contained code and its token and reason as args.
#[test]
fn a_violation_is_a_coded_diagnostic_with_its_token_and_reason() {
    let found = Violation {
        token: "--privileged".to_string(),
        why: Why::FlagNotAllowed,
    };
    assert_eq!(found.code(), "container-runtime-spec-not-contained");
    let args = found.args();
    assert!(args.iter().any(|(k, _)| *k == "token"));
    assert!(args.iter().any(|(k, _)| *k == "why"));
}
