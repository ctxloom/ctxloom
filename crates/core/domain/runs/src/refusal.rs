//! A rejection as a typed refusal, and back.
//!
//! The rules raise a [`RunRejection`]: a stable code, args and English,
//! which the edge prints. On the wire a command refuses with a typed refusal
//! MESSAGE of the protos (`proto/ctxloom/runs/v1`), one per rejection,
//! listed in the `refuses` of the commands that raise it. The `refuse!`
//! macro turns the one into the other for a handler, and
//! `TryFrom<&TypedRefusal>` turns it back for the application, keyed by the
//! refusal's TYPE and by nothing else: the business status a refusal travels
//! under is its message's `(refusal_status)` option, read here from the
//! generated constant, and never decides what a person is told.

use angzarr_embedded::markup::TypedRefusal;

use crate::{
    AlreadyEnqueued, AskIsSettled, AskMessageNotRelayed, AskOptionNotOffered, AskUnknown,
    FatalFinding, FileOnlyCredential, GrantMalformed, LaunchFinding, LaunchRefusals, NeedsRelaunch,
    NoCredential, NoPrompt, NoRun, NotItsStream, NotTheOpenIncarnation, RunIsEnded, RunRejection,
    StoppedBeforeEnqueue, TurnInFlight, UnknownEngine, UntrustedProjectSettings,
};

/// What a command handler fails with for `rejection`: the typed refusal
/// message of the variant, one of the command's `refuses(..)` choice
/// `$choice` (its `From` each listed message), under the status the message
/// declares. A rejection the command lists no message for is a bug of the
/// handler, not a refusal.
macro_rules! refuse {
    ($rejection:ident, $value:expr, $choice:ty, [$($variant:ident $({$($field:ident),*})? => $message:ident),* $(,)?]) => {
        match $value {
            $(
                $rejection::$variant $({$($field),*})? => ::angzarr_embedded::markup::Failed::Rejected {
                    rejection: <$choice>::from($crate::$message { $($($field),*)? }),
                    status: <$crate::$message as $crate::Refusal>::REFUSAL_STATUS,
                },
            )*
            #[allow(unreachable_patterns)]
            other => ::angzarr_embedded::markup::Failed::bug(&other),
        }
    };
}

pub(crate) use refuse;

/// A typed refusal that is none of this domain's (no message of the person
/// reaches: the caller reports the refusal as the runtime made it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NotOurs;

/// The rejection a run command's typed refusal is, by its type.
impl TryFrom<&TypedRefusal> for RunRejection {
    type Error = NotOurs;

    fn try_from(refusal: &TypedRefusal) -> Result<Self, NotOurs> {
        if refusal.object::<AlreadyEnqueued>().is_some() {
            return Ok(RunRejection::AlreadyEnqueued);
        }
        if refusal.object::<NoRun>().is_some() {
            return Ok(RunRejection::NoRun);
        }
        if refusal.object::<StoppedBeforeEnqueue>().is_some() {
            return Ok(RunRejection::StoppedBeforeEnqueue);
        }
        if let Some(NotTheOpenIncarnation { incarnation, open }) = refusal.object() {
            return Ok(RunRejection::NotTheOpenIncarnation { incarnation, open });
        }
        if let Some(TurnInFlight { turn }) = refusal.object() {
            return Ok(RunRejection::TurnInFlight { turn });
        }
        if refusal.object::<RunIsEnded>().is_some() {
            return Ok(RunRejection::Ended);
        }
        if refusal.object::<NotItsStream>().is_some() {
            return Ok(RunRejection::NotItsStream);
        }
        if let Some(NoCredential { engine, variables }) = refusal.object() {
            return Ok(RunRejection::NoCredential { engine, variables });
        }
        if let Some(FileOnlyCredential { engine, variables }) = refusal.object() {
            return Ok(RunRejection::FileOnlyCredential { engine, variables });
        }
        if let Some(UntrustedProjectSettings { paths }) = refusal.object() {
            return Ok(RunRejection::UntrustedProjectSettings { paths });
        }
        if refusal.object::<NoPrompt>().is_some() {
            return Ok(RunRejection::NoPrompt);
        }
        if let Some(AskUnknown { request_id }) = refusal.object() {
            return Ok(RunRejection::AskUnknown { request_id });
        }
        if let Some(AskIsSettled { request_id, how }) = refusal.object() {
            return Ok(RunRejection::AskSettled { request_id, how });
        }
        if let Some(AskOptionNotOffered {
            request_id,
            option,
            offered,
        }) = refusal.object()
        {
            return Ok(RunRejection::AskOptionNotOffered {
                request_id,
                option,
                offered,
            });
        }
        if let Some(AskMessageNotRelayed { request_id, engine }) = refusal.object() {
            return Ok(RunRejection::AskMessageNotRelayed { request_id, engine });
        }
        if let Some(NeedsRelaunch { tree }) = refusal.object() {
            return Ok(RunRejection::NeedsRelaunch { tree });
        }
        if let Some(GrantMalformed { why }) = refusal.object() {
            return Ok(RunRejection::GrantMalformed { why });
        }
        if let Some(UnknownEngine { name, known }) = refusal.object() {
            return Ok(RunRejection::UnknownEngine { name, known });
        }
        if let Some(aggregate) = refusal.object::<LaunchRefusals>() {
            return Ok(launch_refused(aggregate));
        }
        Err(NotOurs)
    }
}

/// The aggregate's rejection: each refusal its fields hold, in the fields'
/// order, which is the checks'.
fn launch_refused(aggregate: LaunchRefusals) -> RunRejection {
    let LaunchRefusals {
        no_prompt,
        unknown_engine,
        no_credential,
        file_only_credential,
        fatal_findings,
        untrusted_project_settings,
        findings,
    } = aggregate;
    let refusals =
        no_prompt
            .into_iter()
            .map(|NoPrompt {}| RunRejection::NoPrompt)
            .chain(
                unknown_engine
                    .into_iter()
                    .map(
                        |UnknownEngine { name, known }| RunRejection::UnknownEngine { name, known },
                    ),
            )
            .chain(
                no_credential
                    .into_iter()
                    .map(
                        |NoCredential { engine, variables }| RunRejection::NoCredential {
                            engine,
                            variables,
                        },
                    ),
            )
            .chain(file_only_credential.into_iter().map(
                |FileOnlyCredential { engine, variables }| RunRejection::FileOnlyCredential {
                    engine,
                    variables,
                },
            ))
            .chain(untrusted_project_settings.into_iter().map(
                |UntrustedProjectSettings { paths }| RunRejection::UntrustedProjectSettings {
                    paths,
                },
            ))
            .collect();
    RunRejection::LaunchRefused {
        refusals,
        fatal_findings,
        findings: findings
            .into_iter()
            .map(
                |FatalFinding {
                     text,
                     remedy,
                     finding,
                 }| LaunchFinding {
                    text,
                    remedy,
                    finding,
                },
            )
            .collect(),
    }
}

#[cfg(test)]
#[path = "refusal.test.rs"]
mod tests;
