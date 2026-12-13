//! The home write set as the CLI asks it: listed through the user's daemon,
//! and one entry narrowed or restored under one request id per call, which a
//! resend to a new daemon carries again so the second send is a duplicate.

use std::sync::{Arc, Mutex};

use daemon_ports::{Called, DaemonApi, Daemons, Unreached};
use daemon_proto::v1;

use super::*;

/// The requests the user's daemons were sent, by the daemon that took them.
type Seen = Arc<Mutex<Vec<(usize, v1::UpdateHomeWriteRequest)>>>;

#[derive(Clone)]
struct Fake {
    n: usize,
    seen: Seen,
    dying: bool,
}

impl DaemonApi for Fake {
    async fn get_daemon(&self, _: v1::GetDaemonRequest) -> Result<v1::Daemon, Called> {
        unreachable!()
    }
    async fn stop_daemon(&self, _: v1::StopDaemonRequest) -> Result<v1::Daemon, Called> {
        unreachable!()
    }
    async fn resolve_project(&self, _: v1::ResolveProjectRequest) -> Result<v1::Project, Called> {
        unreachable!()
    }
    async fn get_project(&self, _: v1::GetProjectRequest) -> Result<v1::Project, Called> {
        unreachable!()
    }
    async fn get_session(&self, _: v1::GetSessionRequest) -> Result<v1::Session, Called> {
        unreachable!()
    }
    async fn list_sessions(
        &self,
        _: v1::ListSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        unreachable!()
    }
    async fn search_sessions(
        &self,
        _: v1::SearchSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        unreachable!()
    }

    async fn list_home_writes(
        &self,
        _: v1::ListHomeWritesRequest,
    ) -> Result<v1::ListHomeWritesResponse, Called> {
        Ok(v1::ListHomeWritesResponse {
            home_writes: vec![v1::HomeWrite {
                name: "distill-target".to_string(),
                ..v1::HomeWrite::default()
            }],
        })
    }

    async fn update_home_write(
        &self,
        request: v1::UpdateHomeWriteRequest,
    ) -> Result<v1::UpdateHomeWriteResponse, Called> {
        self.seen.lock().unwrap().push((self.n, request.clone()));
        if self.dying && self.n == 1 {
            return Err(Called::Unreachable {
                detail: "killed".to_string(),
            });
        }
        Ok(v1::UpdateHomeWriteResponse {
            entry: request.entry,
            disabled: request.disabled,
        })
    }
}

struct Reached {
    next: Mutex<usize>,
    seen: Seen,
    dying: bool,
}

impl Daemons for Reached {
    type Api = Fake;

    async fn serving(&self) -> Result<Option<Fake>, Unreached> {
        unreachable!()
    }

    async fn reach(&self) -> Result<Fake, Unreached> {
        let mut next = self.next.lock().unwrap();
        *next += 1;
        Ok(Fake {
            n: *next,
            seen: Arc::clone(&self.seen),
            dying: self.dying,
        })
    }
}

fn user(dying: bool) -> (Caller<Reached>, Seen) {
    let seen: Seen = Arc::default();
    let ids = Arc::new(Mutex::new(0));
    let caller = Caller::user(
        Reached {
            next: Mutex::new(0),
            seen: Arc::clone(&seen),
            dying,
        },
        "projects/calm-quiet-heron",
        v1::Caller::default(),
        Box::new(move || {
            let mut n = ids.lock().unwrap();
            *n += 1;
            format!("id-{n}")
        }),
    )
    .unwrap();
    (caller, seen)
}

/// The set is listed as the daemon answers it.
#[tokio::test]
async fn the_set_is_listed_as_the_daemon_answers() {
    let (caller, _) = user(false);
    let listed = HomeWrites::list_home_writes(&caller).await.unwrap();
    assert_eq!(listed.home_writes[0].name, "distill-target");
}

/// A narrowing names the entry and the direction, under a request id minted for the call.
#[tokio::test]
async fn an_update_names_the_entry_and_a_minted_request_id() {
    let (caller, seen) = user(false);
    let answered = HomeWrites::update_home_write(&caller, "distill-target", true)
        .await
        .unwrap();
    assert!(answered.disabled);
    let seen = seen.lock().unwrap();
    assert_eq!(
        seen[0].1,
        v1::UpdateHomeWriteRequest {
            entry: "distill-target".to_string(),
            disabled: true,
            request_id: "id-1".to_string(),
        }
    );
}

/// An update resent to a new daemon after the first died carries the same request id, so a daemon that took the first answers the second as a duplicate.
#[tokio::test]
async fn an_update_resent_to_a_new_daemon_carries_the_same_request_id() {
    let (caller, seen) = user(true);
    HomeWrites::update_home_write(&caller, "distill-target", false)
        .await
        .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].1.request_id, seen[1].1.request_id);
    assert_eq!((seen[0].0, seen[1].0), (1, 2));
}
