use coded_diagnostic::catalog::check;

use super::*;

#[test]
fn the_catalog_has_a_message_for_every_error_and_no_other() {
    let problems = check(EN_US.0, EN_US.1, &diagnostic_samples());
    assert_eq!(problems, vec![]);
}

mod limits {
    use crate::limits::{check, check_waiting, GUIDANCE, TEXT_LIMIT, WAITING_LIMIT};
    use crate::Refusal;

    /// At the limit a text passes; one byte over, it is refused with what it is, its size and the limit.
    #[test]
    fn a_text_of_the_limit_passes_and_one_byte_more_is_refused_with_both_sizes() {
        assert_eq!(check(GUIDANCE, TEXT_LIMIT), Ok(()));
        assert_eq!(
            check(GUIDANCE, TEXT_LIMIT + 1),
            Err(Refusal::TooLarge {
                what: "guidance".into(),
                size: TEXT_LIMIT as u64 + 1,
                limit: TEXT_LIMIT as u64
            })
        );
        assert_eq!(check_waiting(WAITING_LIMIT), Ok(()));
        assert!(check_waiting(WAITING_LIMIT + 1).is_err());
    }

    /// A text of the limit fits a message of the bus, with its envelope.
    #[test]
    fn a_text_of_the_limit_and_its_envelope_fit_one_message_of_the_bus() {
        assert!(TEXT_LIMIT + 4096 <= crate::frame::chunk_size(crate::DEFAULT_MAX_PAYLOAD));
    }
}

mod pure {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use futures::future::BoxFuture;

    use crate::frame::{self, Assembler, Mismatch};
    use crate::wire::{self, request::Ask};
    use crate::{AskError, DaemonAnswers, Direct, Refusal, RunnerAsks, ToStart, Who, PROTOCOL};

    /// A refusal goes over the wire as a name and arguments and comes back the same value, whatever it is.
    #[test]
    fn every_refusal_comes_back_from_the_wire_as_it_went() {
        for refusal in Refusal::samples() {
            assert_eq!(Refusal::from_wire(refusal.to_wire()), refusal);
        }
    }

    /// The names are what a later daemon and an earlier runner agree on: no two refusals share one.
    #[test]
    fn no_two_refusals_share_a_name_or_a_code() {
        use coded_diagnostic::Diagnostic as _;
        let all = Refusal::samples();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a.name(), b.name());
                assert_ne!(a.code(), b.code());
            }
        }
    }

    /// A refusal of a newer daemon is kept whole, with its arguments, and not turned into another.
    #[test]
    fn a_refusal_this_version_does_not_know_is_kept_whole() {
        let wired = wire::Refusal {
            name: "from_the_future".into(),
            args: BTreeMap::from([("why".to_owned(), "x".to_owned())]),
        };
        let refusal = Refusal::from_wire(wired.clone());
        assert!(matches!(refusal, Refusal::Unknown { .. }));
        assert_eq!(refusal.to_wire(), wired);
    }

    /// An answer is cut into chunks of at most the size, in order, and put together whatever the order they come in.
    #[test]
    fn chunks_put_together_give_the_answer_whole_in_any_order() {
        let answer: Vec<u8> = (0..=255).cycle().take(10_000).collect();
        let parts = frame::split(&answer, 3_000);
        assert_eq!(parts.len(), 4);
        let mut assembler = Assembler::new();
        let mut done = None;
        for index in [2_usize, 0, 3, 1, 1] {
            let got = assembler
                .add(index as u32, 4, parts[index].to_vec())
                .expect("one count");
            if got.is_some() {
                done = got;
            }
        }
        assert_eq!(done, Some(answer));
    }

    #[test]
    fn a_chunk_that_says_another_count_belongs_to_no_answer_here() {
        let mut assembler = Assembler::new();
        assert_eq!(assembler.add(0, 2, vec![1]), Ok(None));
        assert_eq!(assembler.add(1, 3, vec![2]), Err(Mismatch::Count));
    }

    #[test]
    fn nothing_is_one_empty_chunk_and_a_mark_is_read_back() {
        assert_eq!(frame::split(&[], 10), vec![&[0u8; 0][..]]);
        assert_eq!(frame::parse(&frame::mark(2, 5)), Some((2, 5)));
        assert_eq!(frame::parse("5/5"), None);
        assert_eq!(frame::parse("x"), None);
        assert_eq!(frame::parse("0/0"), None);
    }

    /// A daemon that counts what it was asked and answers a worker's questions.
    #[derive(Default)]
    struct Counting {
        served: AtomicUsize,
    }

    impl DaemonAnswers for Counting {
        fn what_to_start(
            &self,
            who: Who,
            ask: wire::WhatToStart,
        ) -> BoxFuture<'_, Result<ToStart, Refusal>> {
            self.served.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                Ok(ToStart::Order(wire::Order {
                    ask_wait_seconds: 300,
                    cut: Vec::new(),
                    turn_wait_seconds: 600,
                    resume: format!("{}:{}", who.worker, ask.run),
                    ..wire::Order::default()
                }))
            })
        }
        fn open_child(
            &self,
            who: Who,
            _: wire::OpenChild,
        ) -> BoxFuture<'_, Result<wire::ChildOpened, Refusal>> {
            self.served.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                Ok(wire::ChildOpened {
                    worker: who.call,
                    notes: Vec::new(),
                })
            })
        }
        fn send_message(
            &self,
            _: Who,
            _: wire::SendMessage,
        ) -> BoxFuture<'_, Result<wire::Sent, Refusal>> {
            Box::pin(async { Err(Refusal::NoSuchWorker { worker: "x".into() }) })
        }
        fn stop_child(
            &self,
            _: Who,
            _: wire::StopChild,
        ) -> BoxFuture<'_, Result<wire::ChildStopped, Refusal>> {
            Box::pin(async { Ok(wire::ChildStopped::default()) })
        }
        fn clear_child(
            &self,
            _: Who,
            _: wire::ClearChild,
        ) -> BoxFuture<'_, Result<wire::ChildCleared, Refusal>> {
            Box::pin(async { Ok(wire::ChildCleared::default()) })
        }
        fn close_child(
            &self,
            _: Who,
            _: wire::CloseChild,
        ) -> BoxFuture<'_, Result<wire::ChildClosed, Refusal>> {
            Box::pin(async { Ok(wire::ChildClosed::default()) })
        }
        fn list_workers(&self, _: Who) -> BoxFuture<'_, Result<wire::Workers, Refusal>> {
            Box::pin(async { Ok(wire::Workers::default()) })
        }
        fn text(
            &self,
            who: Who,
            ask: wire::Text,
        ) -> BoxFuture<'_, Result<wire::TextHeld, Refusal>> {
            Box::pin(async move {
                Ok(wire::TextHeld {
                    run: format!("{}:{}", who.worker, ask.run),
                    turn: ask.turn,
                    have: ask.offset + ask.text.len() as u64,
                })
            })
        }
    }

    /// The text of a turn is told as the worker's, and what the daemon says it holds comes back; a daemon that has no such answer refuses.
    #[tokio::test]
    async fn the_text_of_a_turn_is_told_and_what_is_held_comes_back() {
        let asks = Direct::new(Arc::new(Counting::default()), "brave-otter");
        let held = asks
            .text(wire::Text {
                run: "r1".into(),
                turn: 2,
                offset: 3,
                text: "abcd".into(),
            })
            .await
            .expect("held");
        assert_eq!(
            held,
            wire::TextHeld {
                run: "brave-otter:r1".into(),
                turn: 2,
                have: 7
            }
        );
    }

    /// The worker that the runner names and the call's id reach the daemon as they were said.
    #[tokio::test]
    async fn the_daemon_is_told_the_worker_and_the_call_that_were_named() {
        let daemon = Arc::new(Counting::default());
        let asks = Direct::new(daemon.clone(), "brave-otter");
        let order = asks
            .what_to_start(wire::WhatToStart { run: "r1".into() })
            .await
            .expect("an order");
        assert_eq!(
            order,
            ToStart::Order(wire::Order {
                ask_wait_seconds: 300,
                cut: Vec::new(),
                turn_wait_seconds: 600,
                resume: "brave-otter:r1".into(),
                ..wire::Order::default()
            })
        );
        let opened = asks
            .open_child("call-7".into(), wire::OpenChild::default())
            .await
            .expect("opened");
        assert_eq!(opened.worker, "call-7");
    }

    /// What the daemon refuses is the refusal, typed, in the asker's error.
    #[tokio::test]
    async fn a_refusal_of_the_daemon_is_the_askers_typed_error() {
        let asks = Direct::new(Arc::new(Counting::default()), "brave-otter");
        let said = asks
            .send_message("c".into(), wire::SendMessage::default())
            .await;
        assert_eq!(
            said.unwrap_err(),
            AskError::Refused(Refusal::NoSuchWorker { worker: "x".into() })
        );
    }

    /// A runner of another version is refused, and the daemon is not asked at all.
    #[tokio::test]
    async fn an_unequal_protocol_is_refused_before_the_daemon_is_asked() {
        let daemon = Arc::new(Counting::default());
        let asks = Direct::new(daemon.clone(), "brave-otter").speaking(PROTOCOL + 1);
        let said = asks
            .what_to_start(wire::WhatToStart::default())
            .await
            .unwrap_err();
        assert_eq!(
            said,
            AskError::Refused(Refusal::ProtocolUnequal {
                runner: PROTOCOL + 1,
                daemon: PROTOCOL
            })
        );
        assert_eq!(daemon.served.load(Ordering::SeqCst), 0);
    }

    /// An answer of another version is refused by the asker, whatever it holds.
    #[test]
    fn an_answer_of_another_protocol_is_not_acted_on() {
        let answer = wire::Answer {
            protocol: PROTOCOL + 1,
            outcome: Some(wire::answer::Outcome::Workers(wire::Workers::default())),
        };
        assert_eq!(
            crate::outcome_of(answer),
            Err(AskError::Refused(Refusal::ProtocolUnequal {
                runner: PROTOCOL,
                daemon: PROTOCOL + 1
            }))
        );
    }

    /// An answer of the wrong kind is garbled, not taken for the one asked for.
    #[test]
    fn an_answer_of_the_wrong_kind_is_garbled() {
        let outcome = wire::answer::Outcome::Workers(wire::Workers::default());
        assert!(matches!(
            crate::expect::sent(outcome),
            Err(AskError::Garbled { .. })
        ));
        let _ = Ask::ListWorkers(wire::ListWorkers {});
    }
}

mod door_record {
    use crate::DoorRecord;
    use bearer_token::Token;

    /// A certificate is any DER that the record accepts; the door's own is made by local-tls where it is served.
    fn cert() -> local_record::PublicCert {
        local_record::PublicCert::from_der(vec![0x30, 0x03, 0x02, 0x01, 0x01]).expect("a der")
    }

    fn record() -> DoorRecord {
        DoorRecord {
            worker: "amber-quiet-heron".into(),
            run: "amber-quiet-heron.2".into(),
            endpoint: "https://127.0.0.1:4433".into(),
            cert: cert(),
            key: Token::from_bytes([7; 32]),
            pid: 77,
        }
    }

    /// What the daemon writes is what a runner reads: the worker and the run the key names, where the door is, and the key.
    #[test]
    fn a_record_comes_back_as_it_was_written() {
        let written = record();
        let read = DoorRecord::decode(&written.encode().expect("encoded")).expect("read");
        assert_eq!(read, written);
    }

    /// A file that was cut, or is another's, is no record; one without a worker or a run names nobody.
    #[test]
    fn a_cut_file_and_a_file_that_names_nobody_are_no_record() {
        let bytes = record().encode().expect("encoded");
        assert!(DoorRecord::decode(&bytes[..bytes.len() / 2]).is_none());
        assert!(DoorRecord::decode(b"").is_none());
        let mut nobody = record();
        nobody.run = String::new();
        assert!(DoorRecord::decode(&nobody.encode().expect("encoded")).is_none());
    }

    #[test]
    fn the_key_is_in_no_debug() {
        let shown = format!("{:?}", record());
        assert!(
            !shown.contains(&*Token::from_bytes([7; 32]).to_text()),
            "{shown}"
        );
    }
}
