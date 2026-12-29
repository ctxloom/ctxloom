//! The sentences of the rules about what a profile gives: a profile that cannot be put together as it is written, what is only said, and
//! the order. The library is files that a scenario writes (`library_fixture`); the worker is started in the role of its `agents:`.

use super::{sentence, Sentence};
use crate::reasons::{expect, wrong, Check};
use crate::sentences::library::{blocks, item_of, start_own, text_of};
use crate::world::World;

/// The words between quotes in `text`, in order.
fn quoted(text: &str) -> Vec<String> {
    text.split('"')
        .enumerate()
        .filter(|(i, _)| i % 2 == 1)
        .map(|(_, part)| part.to_owned())
        .collect()
}

/// Sets up the library for a role `developer` whose profile has one fault, in the words of the outline's row.
fn faulty_profile(w: &mut World, role: &str, fault: &str) -> Check {
    w.d.library = Default::default();
    for name in ["naming", "errors"] {
        w.d.library.fragment("house", name, &text_of(name));
    }
    let gone = quoted(fault).into_iter().next().unwrap_or_default();
    let mut bundles = vec!["house".to_owned()];
    let extra = if fault.starts_with("names the bundle") {
        bundles.push(gone);
        String::new()
    } else if fault.starts_with("names the fragment") {
        format!("fragments: [house#fragments/{gone}]\n")
    } else if fault.starts_with("has the parent") {
        format!("parents: [{gone}]\n")
    } else if fault.starts_with("names the command") {
        format!("commands: [house#prompts/{gone}]\n")
    } else if fault.starts_with("names the skill") {
        format!("skills: [house#skills/{gone}]\n")
    } else if fault.starts_with("names the tag") {
        format!("select_tags: [{gone}]\n")
    } else if fault.starts_with("names two bundles") {
        w.d.library.fragment("extra", "speed", &text_of("speed"));
        w.d.library.servers.push(("house".into(), gone.clone()));
        w.d.library.servers.push(("extra".into(), gone));
        bundles.push("extra".to_owned());
        String::new()
    } else {
        return Err(wrong(format!("no fault is set up for: {fault}")));
    };
    let names: Vec<&str> = bundles.iter().map(String::as_str).collect();
    w.d.library.role(role, &names);
    w.d.library.profile_extra.push((role.to_owned(), extra));
    w.write_library(role)
}

/// The name that the worker has when Alice asks again: the first call was refused, and a name that a call was written down for is not
/// given to another.
const AGAIN: &str = "brisk-copper-moth";

/// What was said where the start was asked for: Alice's terminal.
fn said(w: &World) -> String {
    w.workers
        .get(&w.cur)
        .and_then(|s| s.terminal.as_ref())
        .map(crate::driver::Terminal::screen)
        .unwrap_or_default()
}

pub fn add(t: &mut Vec<Sentence>) {
    given(t);
    when(t);
    then(t);
}

fn given(t: &mut Vec<Sentence>) {
    sentence(t, r#"a role @Q whose profile (.+)"#, |w, a| {
        faulty_profile(w, a.get(1), a.get(2))
    });
    sentence(
        t,
        r#"the bundle @Q with the fragments @Q, @Q and @Q"#,
        |w, a| {
            w.d.library = Default::default();
            for name in [a.get(2), a.get(3), a.get(4)] {
                w.d.library.fragment(a.get(1), name, &text_of(name));
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"the bundle @Q with the fragments @Q, which has the tag @Q, and @Q"#,
        |w, a| {
            w.d.library.fragment(a.get(1), a.get(2), &text_of(a.get(2)));
            if let Some((_, fragments)) =
                w.d.library.bundles.iter_mut().find(|(n, _)| n == a.get(1))
            {
                for f in fragments.iter_mut().filter(|f| f.name == a.get(2)) {
                    f.tags.push(a.get(3).to_owned());
                }
            }
            w.d.library.fragment(a.get(1), a.get(4), &text_of(a.get(4)));
            Ok(())
        },
    );
    sentence(
        t,
        r#"a profile that names the bundle @Q, the fragment @Q of the bundle @Q, and the tag @Q, (.+)"#,
        |w, a| {
            let (bundle, single, of, tag) = (a.get(1), a.get(2), a.get(3), a.get(4));
            let priorities = quoted(a.get(5));
            let mut extra =
                format!("select_tags: [{tag}]\nfragments:\n  - {of}#fragments/{single}\n");
            // A priority is a number that a profile's file may give a fragment it names: here to two fragments of the bundle.
            for (name, priority) in priorities.iter().zip([10, 5]) {
                extra.push_str(&format!(
                    "  - name: {bundle}#fragments/{name}\n    priority: {priority}\n"
                ));
            }
            w.d.library.role("developer", &[bundle]);
            w.d.library
                .profile_extra
                .push(("developer".to_owned(), extra));
            w.write_library("developer")
        },
    );
}

fn when(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"Alice starts a worker of her own in a role with that profile"#,
        |w, _| start_own(w, "developer"),
    );
    sentence(t, r#"Alice starts it again with @Q"#, |w, a| {
        let role = w
            .workers
            .get(&w.cur)
            .map(|s| s.role.clone())
            .ok_or_else(|| wrong("no worker was asked for"))?;
        // The first command ended with its refusal: it is no longer one of the commands that a wait is cut short by.
        w.workers.remove(&w.cur);
        w.cur = AGAIN.to_owned();
        w.start_own_with(AGAIN, &role, &[a.get(1)])
    });
}

fn then(t: &mut Vec<Sentence>) {
    sentence(t, r#"it is refused, naming (".*)"#, |w, a| {
        let screen = said(w);
        let words = quoted(a.get(1));
        for name in &words {
            expect(screen.contains(name.as_str()), || {
                format!("the refusal does not name {name:?}: {screen}")
            })?;
        }
        if a.get(1).contains("its bundle") {
            expect(screen.contains("house"), || {
                format!("the refusal does not name the bundle: {screen}")
            })?;
        }
        if a.get(1).contains("both of the bundles") {
            expect(screen.contains("house") && screen.contains("extra"), || {
                format!("the refusal does not name both bundles: {screen}")
            })?;
        }
        Ok(())
    });
    sentence(t, r#"the agent was started"#, |w, _| {
        expect(!w.runs_of(&w.cur).is_empty(), || {
            format!("the agent was not started: {}", said(w))
        })
    });
    sentence(
        t,
        r#"the agent was started, and her terminal names (".*)"#,
        |w, a| {
            expect(!w.runs_of(&w.cur).is_empty(), || {
                format!("the agent was not started: {}", said(w))
            })?;
            let screen = said(w);
            for name in quoted(a.get(1)) {
                expect(screen.contains(name.as_str()), || {
                    format!("her terminal does not name {name:?}: {screen}")
                })?;
            }
            Ok(())
        },
    );
    sentence(t, r#"her terminal names @Q, and says why"#, |w, a| {
        let screen = said(w);
        expect(screen.contains(a.get(1)), || {
            format!("her terminal does not name {:?}: {screen}", a.get(1))
        })?;
        expect(
            screen.contains("is not there") || screen.contains("no fragment carries"),
            || format!("her terminal does not say why: {screen}"),
        )
    });
    sentence(
        t,
        r#"the agent was given the fragments in the order @Q, @Q, @Q, @Q, @Q"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            let got: Vec<String> = blocks(&given)
                .iter()
                .map(|(name, _)| item_of(name).to_owned())
                .collect();
            let wanted: Vec<String> = (1..=5).map(|i| a.get(i).to_owned()).collect();
            expect(got == wanted, || {
                format!("the order was {got:?}, not {wanted:?}")
            })
        },
    );
}
