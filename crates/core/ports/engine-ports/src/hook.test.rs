use coded_diagnostic::Diagnostic;

use crate::hook::{
    endpoint_url, hook_environment, name_the_run, parse_endpoint, Bearer, BearerError, Dial,
    EndpointError, HolderId, RedactedEnv, BEARER_VARIABLE, ENDPOINT_VARIABLE, HOOK_VARIABLES,
    INCARNATION_VARIABLE, LISTENER_VARIABLES, RUN_VARIABLE, SESSION_VARIABLE, TLS_CERT_VARIABLE,
};
use crate::{cert_to_env_value, PublicCert, Token};

/// The run's session, as its engine is told it.
const SESSION_TEXT: &str = "5f0c7a52-1111-5111-8111-000000000001";

fn cert() -> PublicCert {
    PublicCert::from_der(vec![0x30, 0x03, 0x01, 0x02, 0x03]).unwrap()
}

const RUN_TEXT: &str = "00010203-0405-5607-8aaa-bbccddeeff10";

fn token() -> Token {
    Token::from_bytes([0x5e; 32])
}

/// The endpoint told to a hook is an https URL of host and port, with an IPv6
/// host in brackets.
#[test]
fn the_told_endpoint_is_an_https_url_of_host_and_port() {
    assert_eq!(
        endpoint_url("127.0.0.1", 40123).unwrap(),
        "https://127.0.0.1:40123"
    );
    assert_eq!(
        endpoint_url("host.docker.internal", 7).unwrap(),
        "https://host.docker.internal:7"
    );
    assert_eq!(endpoint_url("::1", 9).unwrap(), "https://[::1]:9");
}

/// Port 0 is a request to bind, never a place to dial, so it is refused whether
/// built or parsed.
#[test]
fn port_zero_is_no_endpoint() {
    assert_eq!(
        endpoint_url("127.0.0.1", 0).unwrap_err(),
        EndpointError::PortZero {
            endpoint: "https://127.0.0.1:0".to_string()
        }
    );
    assert_eq!(
        endpoint_url("::1", 0).unwrap_err(),
        EndpointError::PortZero {
            endpoint: "https://[::1]:0".to_string()
        }
    );
    for text in ["https://h:0", "http://h:0", "https://[::1]:0"] {
        assert_eq!(
            parse_endpoint(text).unwrap_err(),
            EndpointError::PortZero {
                endpoint: text.to_string()
            },
            "{text}"
        );
    }
    assert!(endpoint_url("h", 1).is_ok());
    assert!(parse_endpoint("https://h:1").is_ok());
}

/// A told endpoint URL parses back to the host and port it was built from.
#[test]
fn a_told_url_parses_back_to_the_dial() {
    for (host, port) in [
        ("127.0.0.1", 40123),
        ("host.containers.internal", 65535),
        ("::1", 1),
    ] {
        let url = endpoint_url(host, port).unwrap();
        let dial = parse_endpoint(&url).unwrap();
        assert_eq!(
            dial,
            Dial {
                host: host.to_string(),
                port
            }
        );
        assert_eq!(dial.url(), url);
    }
}

/// A plaintext http endpoint is a typed refusal, not a dial, so a hook is never
/// downgraded.
#[test]
fn a_plaintext_endpoint_is_refused() {
    for text in [
        "http://127.0.0.1:9",
        "http://[::1]:9",
        "http://h.example:65535",
    ] {
        let error = parse_endpoint(text).unwrap_err();
        assert_eq!(
            error,
            EndpointError::Plaintext {
                endpoint: text.to_string()
            },
            "{text}"
        );
        assert_eq!(error.code(), "run-ports-endpoint-plaintext");
    }
    assert_eq!(
        parse_endpoint("https://127.0.0.1:9").unwrap().url(),
        "https://127.0.0.1:9"
    );
}

/// Text that is not a listener URL is refused as malformed, and a well-formed
/// URL of another scheme as a scheme error.
#[test]
fn what_is_not_a_listener_url_is_refused() {
    for text in [
        "",
        "127.0.0.1:9",
        "http://",
        "http://:9",
        "http://h",
        "http://h:65536",
        "http://h:x",
        "http://h:9/path",
        "http://u@h:9",
        "http://[::1:9",
        "/run/user/1000/ctxloom/a.sock",
    ] {
        assert_eq!(
            parse_endpoint(text).unwrap_err(),
            EndpointError::Malformed {
                endpoint: text.to_string()
            },
            "{text}"
        );
    }
    assert_eq!(
        parse_endpoint("ftp://h:9").unwrap_err(),
        EndpointError::Scheme {
            scheme: "ftp".to_string()
        }
    );
}

/// A run's bearer is its kind, its root and the token in hex, dot-joined, and parses back to a
/// holder naming that run.
#[test]
fn the_bearer_is_the_kind_the_holder_and_the_token_and_parses_back() {
    let bearer = Bearer::compose(RUN_TEXT, &token());
    assert_eq!(
        bearer.expose(),
        format!("r.{RUN_TEXT}.{}", *token().to_text())
    );
    let (holder, parsed) = Bearer::parse(bearer.expose()).unwrap();
    assert_eq!(holder, HolderId::run(RUN_TEXT));
    assert_eq!(parsed, token());
}

/// A site's bearer is the same shape under the kind `s`, and parses back to a site holder.
#[test]
fn a_sites_bearer_names_a_site_holder() {
    let site = HolderId::site(SESSION_TEXT);
    let bearer = Bearer::compose_for(&site, &token());
    assert_eq!(
        bearer.expose(),
        format!("s.{SESSION_TEXT}.{}", *token().to_text())
    );
    assert_eq!(
        Bearer::parse(bearer.expose()).unwrap(),
        (site.clone(), token())
    );
    assert_ne!(site, HolderId::run(SESSION_TEXT), "the kind is part of who");
}

/// The user bearer is the token alone, which a holder's bearer parse does not take
/// for one, and it renders as redacted.
#[test]
fn the_user_bearer_is_the_token_alone() {
    let token = Token::from_bytes([0xab; 32]);
    let bearer = Bearer::user(&token);
    assert_eq!(bearer.expose(), token.to_text().to_string());
    assert!(Bearer::parse(bearer.expose()).is_err());
    assert_eq!(format!("{bearer:?}"), "Bearer(redacted)");
}

/// A malformed bearer is refused with only its length, never echoing the
/// secret: the old two-part form, an unknown kind, an empty holder, a bad token.
#[test]
fn a_malformed_bearer_is_refused_without_echoing_it() {
    let secret = token().to_text().to_string();
    let cases = [
        secret.clone(),
        format!("{RUN_TEXT}.{secret}"),
        format!("x.{RUN_TEXT}.{secret}"),
        format!("r..{secret}"),
        format!(".{RUN_TEXT}.{secret}"),
        format!("r.{RUN_TEXT}.{}", &secret[1..]),
        format!("r.{RUN_TEXT}.{}", secret.replace('5', "g")),
        format!("r.{RUN_TEXT}."),
        format!("s.{RUN_TEXT}"),
        String::new(),
    ];
    for text in cases {
        let error = Bearer::parse(&text).unwrap_err();
        assert_eq!(
            error,
            BearerError::Malformed {
                length: text.len() as u64
            }
        );
        assert_eq!(error.code(), "run-ports-bearer-malformed");
        assert!(!format!("{error} {error:?}").contains(&secret));
    }
}

/// Nothing a person or a log can render holds the secret: not the bearer,
/// token, hook environment or error (owner ruling 2026-11-09, item 16).
#[test]
fn the_secret_is_in_no_debug_display_or_error_rendering() {
    let secret = token().to_text().to_string();
    let bearer = Bearer::compose(RUN_TEXT, &token());
    assert_eq!(format!("{bearer:?}"), "Bearer(redacted)");
    assert!(!format!("{:?}", token()).contains(&secret));
    let env = hook_environment(
        "https://127.0.0.1:9",
        RUN_TEXT,
        SESSION_TEXT,
        &token(),
        &cert(),
    );
    let shown = format!("{:?}", RedactedEnv(&env));
    assert!(!shown.contains(&secret), "{shown}");
    assert!(shown.contains(BEARER_VARIABLE));
    // Every value is withheld, public or not: the names alone render.
    assert!(!shown.contains("https://127.0.0.1:9"), "{shown}");
    assert!(!shown.contains(&cert_to_env_value(&cert())), "{shown}");
    assert!(shown.contains(ENDPOINT_VARIABLE) && shown.contains(TLS_CERT_VARIABLE));
    assert!(!BearerError::Malformed { length: 3 }
        .to_string()
        .contains(&secret));
}

/// The environment a hook is given holds the endpoint, the bearer, the run, the
/// certificate and the session.
#[test]
fn the_hook_environment_is_the_endpoint_the_bearer_the_run_and_the_certificate() {
    let env = hook_environment(
        "https://127.0.0.1:9",
        RUN_TEXT,
        SESSION_TEXT,
        &token(),
        &cert(),
    );
    assert_eq!(env.len(), 5);
    assert_eq!(env[crate::SESSION_VARIABLE], SESSION_TEXT);
    assert_eq!(env[ENDPOINT_VARIABLE], "https://127.0.0.1:9");
    assert_eq!(env[RUN_VARIABLE], RUN_TEXT);
    assert_eq!(
        env[BEARER_VARIABLE],
        Bearer::compose(RUN_TEXT, &token()).expose()
    );
    assert_eq!(env[TLS_CERT_VARIABLE], cert_to_env_value(&cert()));
    assert_eq!(TLS_CERT_VARIABLE, "CTXLOOM_TLS_CERT");
    assert_eq!(
        HOOK_VARIABLES,
        [
            "CTXLOOM_ENDPOINT",
            "CTXLOOM_BEARER",
            "CTXLOOM_RUN",
            "CTXLOOM_INCARNATION",
            "CTXLOOM_TLS_CERT",
            "CTXLOOM_SESSION"
        ]
    );
}

/// Each endpoint error displays as its code and args exactly.
#[test]
fn the_endpoint_errors_display_and_report_their_args_exactly() {
    let malformed = EndpointError::Malformed {
        endpoint: "x".to_string(),
    };
    assert_eq!(
        malformed.to_string(),
        "run-ports-endpoint-malformed endpoint=x"
    );
    assert_eq!(malformed.args().len(), 1);
    assert_eq!(
        EndpointError::Scheme {
            scheme: "ftp".to_string()
        }
        .to_string(),
        "run-ports-endpoint-scheme scheme=ftp"
    );
    assert_eq!(
        EndpointError::Plaintext {
            endpoint: "x".to_string()
        }
        .to_string(),
        "run-ports-endpoint-plaintext endpoint=x"
    );
    assert_eq!(
        EndpointError::PortZero {
            endpoint: "x".to_string()
        }
        .to_string(),
        "run-ports-endpoint-port-zero endpoint=x"
    );
}

/// The bearer error displays as its code and reports only its length.
#[test]
fn the_bearer_error_displays_and_reports_its_length_exactly() {
    let error = BearerError::Malformed { length: 7 };
    assert_eq!(error.to_string(), "run-ports-bearer-malformed length=7");
    let args = error.args();
    assert_eq!(args.len(), 1);
    assert_eq!(args[0].0, "length");
}

/// An empty scheme or one with an illegal character is malformed; only a well-
/// formed other scheme is a scheme error.
#[test]
fn an_empty_or_illegal_scheme_is_malformed_and_a_legal_other_one_is_a_scheme_error() {
    for text in [
        "://h:9",
        "ht tp://h:9",
        "ht_tp://h:9",
        "ht/tp://h:9",
        "h\ttp://h:9",
    ] {
        assert_eq!(
            parse_endpoint(text).unwrap_err(),
            EndpointError::Malformed {
                endpoint: text.to_string()
            },
            "{text:?}"
        );
    }
    for scheme in ["ftp", "ws+x", "a-b", "a.b", "h2"] {
        assert_eq!(
            parse_endpoint(&format!("{scheme}://h:9")).unwrap_err(),
            EndpointError::Scheme {
                scheme: scheme.to_string()
            },
            "{scheme}"
        );
    }
}

/// A hook addresses its facts to the session the run names, told in the
/// engine's environment like the run itself and never read from a file in the
/// session's directory (review finding 6, ruling 87).
#[test]
fn the_runs_session_is_one_of_the_variables_a_hook_is_given() {
    assert_eq!(crate::SESSION_VARIABLE, "CTXLOOM_SESSION");
    assert!(
        HOOK_VARIABLES.contains(&crate::SESSION_VARIABLE),
        "{HOOK_VARIABLES:?}"
    );
}

/// A host run's engine is told its session and run and none of the inherited
/// hook variables, whatever it inherited (slice 4 U7, s4-Q3, OD-13).
#[test]
fn a_host_run_names_its_session_and_run_and_passes_on_no_inherited_hook_variable() {
    let mut env: std::collections::BTreeMap<String, String> = HOOK_VARIABLES
        .iter()
        .map(|name| (name.to_string(), "inherited".to_string()))
        .chain([("LANG".to_string(), "C".to_string())])
        .collect();
    name_the_run(&mut env, "the-run", 3, SESSION_TEXT, None);
    assert_eq!(
        env,
        std::collections::BTreeMap::from([
            ("LANG".to_string(), "C".to_string()),
            (RUN_VARIABLE.to_string(), "the-run".to_string()),
            (INCARNATION_VARIABLE.to_string(), "3".to_string()),
            (SESSION_VARIABLE.to_string(), SESSION_TEXT.to_string()),
        ])
    );
}

/// The listener variables are the endpoint, bearer and certificate, all of them
/// hook variables.
#[test]
fn the_listener_variables_are_the_endpoint_the_bearer_and_the_certificate() {
    assert_eq!(
        LISTENER_VARIABLES,
        [ENDPOINT_VARIABLE, BEARER_VARIABLE, TLS_CERT_VARIABLE]
    );
    for name in LISTENER_VARIABLES {
        assert!(HOOK_VARIABLES.contains(&name), "{name}");
    }
}

/// The delegation limit a session was granted is told in the environment its
/// MCP server inherits, and one inherited from the caller's own session is
/// never passed on (R9).
#[test]
fn a_host_run_is_told_its_delegation_limit_and_inherits_none() {
    let inherited = || {
        std::collections::BTreeMap::from([(
            crate::DELEGATION_LIMIT_VARIABLE.to_string(),
            "99".to_string(),
        )])
    };
    let mut told = inherited();
    name_the_run(&mut told, "the-run", 1, SESSION_TEXT, Some(0));
    assert_eq!(told[crate::DELEGATION_LIMIT_VARIABLE], "0");
    let mut none = inherited();
    name_the_run(&mut none, "the-run", 1, SESSION_TEXT, None);
    assert!(!none.contains_key(crate::DELEGATION_LIMIT_VARIABLE));
    assert_eq!(crate::DELEGATION_LIMIT_VARIABLE, "CTXLOOM_DELEGATION_LIMIT");
}
