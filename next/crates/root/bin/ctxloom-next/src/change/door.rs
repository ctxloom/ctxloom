//! The daemon, told over its door: the person's service, under the key of its record, as every command of the person's does.

use std::sync::Arc;

use door_proto::person::v1 as wire;
use tokio::runtime::Handle;
use worker_cli::{new_call_id, Desk, GrpcDesk};

use super::shape::Touch;
use super::tell::Told;

/// A daemon that serves, or the reason none does: the change is made all the same, and told at the next use.
pub enum ByDoor {
    Serving {
        desk: Arc<GrpcDesk>,
        /// The runtime the command runs in: its calls are made from the command's own thread, which the runtime gives up to them.
        runtime: Handle,
    },
    Down(String),
}

impl ByDoor {
    /// The desk and the runtime, or why no daemon is there to tell.
    fn at(&self) -> Result<(&GrpcDesk, &Handle), String> {
        match self {
            ByDoor::Serving { desk, runtime } => Ok((desk, runtime)),
            ByDoor::Down(why) => Err(why.clone()),
        }
    }

    /// A call made from the command's own thread, which the runtime gives up to it while it waits.
    fn call<T>(
        runtime: &Handle,
        made: impl std::future::Future<Output = Result<T, worker_cli::CliError>>,
    ) -> Result<T, String> {
        tokio::task::block_in_place(|| runtime.block_on(made)).map_err(|e| e.to_string())
    }
}

impl Told for ByDoor {
    fn looked(&self, library: &str, files: &[(String, String)]) -> Result<(), String> {
        let (desk, runtime) = self.at()?;
        let request = wire::ObserveLibraryRequest {
            call_id: new_call_id(),
            library: library.to_string(),
            files: files
                .iter()
                .map(|(path, id)| wire::LibraryFile {
                    path: path.clone(),
                    id: id.clone(),
                })
                .collect(),
        };
        let answer = Self::call(runtime, desk.observe_library(request))?;
        match answer.answer {
            Some(wire::observe_library_answer::Answer::Done(_)) => Ok(()),
            _ => Err("the daemon refused the look".to_string()),
        }
    }

    fn made(&self, library: &str, change: &str, files: &[Touch]) -> Result<(), String> {
        let (desk, runtime) = self.at()?;
        let request = wire::RecordLibraryChangeRequest {
            call_id: new_call_id(),
            library: library.to_string(),
            change: change.to_string(),
            files: files
                .iter()
                .map(|t| wire::LibraryChange {
                    file: t.file.clone(),
                    before: t.before.clone(),
                    after: t.after.clone(),
                })
                .collect(),
        };
        let answer = Self::call(runtime, desk.record_library_change(request))?;
        match answer.answer {
            Some(wire::record_library_change_answer::Answer::Done(_)) => Ok(()),
            _ => Err("the daemon refused the change".to_string()),
        }
    }
}
