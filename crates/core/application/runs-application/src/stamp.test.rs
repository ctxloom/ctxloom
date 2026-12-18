//! The stamping seam (D28 S-f). NEW-DESIGN.

use angzarr_embedded::v1::Uuid;
use sessions::{
    ClearChild, CloseSession, Delivery, LaunchChild, RepurposeChild, RequestRetitle, SendMessage,
    SessionCommand, SessionRef, SetKept, SetSessionTitle, TargetTrust,
};

use crate::identity::Identity;
use crate::stamped;

fn forged() -> Option<SessionRef> {
    Some(SessionRef {
        project_id: "elsewhere".to_string(),
        session: "forged".to_string(),
    })
}

fn who() -> Identity {
    Identity {
        run: Uuid::from_bytes([1; 16]),
        session: Uuid::from_bytes([2; 16]),
        incarnation: 1,
        harp: "owl".to_string(),
        depth: 0,
    }
}

fn requester_of(command: &SessionCommand) -> Option<SessionRef> {
    match command {
        SessionCommand::CloseSession(c) => c.requester.clone(),
        SessionCommand::SendMessage(c) => c.requester.clone(),
        SessionCommand::ClearChild(c) => c.requester.clone(),
        SessionCommand::RepurposeChild(c) => c.requester.clone(),
        SessionCommand::LaunchChild(c) => c.requester.clone(),
        SessionCommand::SetSessionTitle(c) => c.requester.clone(),
        SessionCommand::RequestRetitle(c) => c.requester.clone(),
        _ => None,
    }
}

/// The requester stamped for a credential is the identity's own session in the project the listener
/// serves.
#[test]
fn the_requester_is_the_identitys_session_in_the_listeners_project() {
    assert_eq!(
        who().requester("calm-otter"),
        SessionRef {
            project_id: "calm-otter".to_string(),
            session: "02020202-0202-0202-0202-020202020202".to_string(),
        }
    );
}

/// Whatever requester a payload names (forged or absent), every owner-guarded session command
/// leaves stamped with the credential's requester.
#[test]
fn every_guarded_command_is_stamped_with_the_credentials_requester() {
    let me = who().requester("calm-otter");
    let commands: Vec<SessionCommand> = vec![
        CloseSession {
            cause: "c".to_string(),
            requester: forged(),
            idle: None,
        }
        .into(),
        SendMessage {
            message_id: "m".to_string(),
            delivery: Delivery::Wake,
            text: String::new(),
            requester: forged(),
            in_reply_to: None,
            record_unwakeable: false,
            sender_turn: None,
            notice_of: None,
        }
        .into(),
        ClearChild {
            clear_id: "c".to_string(),
            requester: None,
        }
        .into(),
        RepurposeChild {
            clear_id: "c".to_string(),
            title: "t".to_string(),
            message_id: "m".to_string(),
            text: "x".to_string(),
            requester: None,
        }
        .into(),
        LaunchChild {
            child_project_id: String::new(),
            harp: String::new(),
            output_dir: String::new(),
            child_session: String::new(),
            child_root: String::new(),
            trust: TargetTrust {
                same_project: true,
                trusted: false,
            },
            delegation_limit: 1,
            requester: forged(),
            runtime: String::new(),
            workspace: String::new(),
            launch: None,
        }
        .into(),
    ];
    let commands = commands.into_iter().chain([
        SetSessionTitle {
            title: "t".to_string(),
            requester: forged(),
        }
        .into(),
        RequestRetitle {
            id: "r".to_string(),
            requester: None,
        }
        .into(),
    ]);
    for command in commands {
        let stamped = stamped(command, &me);
        assert_eq!(requester_of(&stamped), Some(me.clone()), "{stamped:?}");
    }
}

/// A command that carries no requester passes through stamping untouched.
#[test]
fn a_command_the_owner_rule_does_not_guard_is_unchanged() {
    let keep: SessionCommand = SetKept { kept: true }.into();
    assert_eq!(stamped(keep.clone(), &who().requester("p")), keep);
}
