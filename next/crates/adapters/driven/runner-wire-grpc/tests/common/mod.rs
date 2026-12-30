//! What the attach and projection tests share: a daemon that answers no question, and a real file system.

use std::path::Path;
use std::sync::Arc;

use file_system::Fs;
use runner_wire::{DaemonAnswers, Refusal, Who};

/// The daemon as far as these tests go: it answers no question.
pub struct Silent;

macro_rules! no {
    ($name:ident, $ask:ty, $answer:ty) => {
        fn $name(
            &self,
            _: Who,
            _: $ask,
        ) -> futures::future::BoxFuture<'_, Result<$answer, Refusal>> {
            unreachable!()
        }
    };
}

impl DaemonAnswers for Silent {
    no!(
        what_to_start,
        runner_wire::wire::WhatToStart,
        runner_wire::ToStart
    );
    no!(
        open_child,
        runner_wire::wire::OpenChild,
        runner_wire::wire::ChildOpened
    );
    no!(
        send_message,
        runner_wire::wire::SendMessage,
        runner_wire::wire::Sent
    );
    no!(
        stop_child,
        runner_wire::wire::StopChild,
        runner_wire::wire::ChildStopped
    );
    no!(
        clear_child,
        runner_wire::wire::ClearChild,
        runner_wire::wire::ChildCleared
    );
    no!(
        close_child,
        runner_wire::wire::CloseChild,
        runner_wire::wire::ChildClosed
    );
    fn list_workers(
        &self,
        _: Who,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::Workers, Refusal>> {
        unreachable!()
    }
}

pub fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).expect("a file system"))
}
