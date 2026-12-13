use std::sync::Mutex;

use super::*;

/// A version control that only counts what `commit` is asked.
#[derive(Default)]
struct Counting(Mutex<Vec<Commit>>);

impl LibraryVcs for Counting {
    fn open(&self, _: &str, _: Option<&Revision>) -> Result<Option<Checkout>, Failure> {
        Ok(None)
    }

    fn list(&self, _: &str, _: Option<&Revision>) -> Result<Vec<Base>, Failure> {
        Ok(Vec::new())
    }

    fn commit(&self, _: &str, change: &Commit) -> Result<Option<Revision>, Failure> {
        self.0.lock().unwrap().push(change.clone());
        Ok(Some(Revision::new("rev-1")))
    }

    fn integrate(&self, _: &str, _: &Revision) -> Result<Integrated, Failure> {
        Ok(Integrated::Unreachable)
    }

    fn advance(&self, _: &str, to: &Revision) -> Result<Revision, Failure> {
        Ok(to.clone())
    }

    fn diff(&self, _: &str, _: &Revision, _: &Revision) -> Result<Vec<Base>, Failure> {
        Ok(Vec::new())
    }

    fn show(&self, _: &str, _: &Revision, _: &str) -> Result<Option<Vec<u8>>, Failure> {
        Ok(None)
    }

    fn release(&self, _: &str) -> Result<(), Failure> {
        Ok(())
    }
}

fn change(request: &str) -> Commit {
    Commit {
        request_id: request.to_string(),
        run: None,
        subject: "move".to_string(),
        paths: vec!["a".to_string()],
    }
}

/// A version control that has nothing more to say about a step records its change as `commit`
/// does: no check of what it left, and no destination.
#[test]
fn test_the_default_record_is_a_commit_of_the_steps_change() {
    let vcs = Counting::default();
    let step = Step {
        change: change("req-1"),
        left: vec![Left {
            path: "a".to_string(),
            oid: "x".to_string(),
            executable: Some(false),
            like: None,
        }],
        destination: Some(Destination {
            tree: "/other".to_string(),
            change: change("req-1"),
            left: Vec::new(),
        }),
    };
    let recorded = vcs.record("/tree", &step).unwrap();
    assert_eq!(recorded.revision, Some(Revision::new("rev-1")));
    assert!(matches!(recorded.destination, Ok(None)));
    assert_eq!(*vcs.0.lock().unwrap(), vec![change("req-1")]);
}
