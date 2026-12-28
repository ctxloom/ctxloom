use super::{ring_all, Pipe};
use test_dir::TestDir;

/// Somebody who rings the directory while a pipe is being made does not take it for a dead process's: it is made, and
/// rings from then on.
#[test]
fn a_pipe_being_made_is_not_removed_by_whoever_rings() {
    let dir = TestDir::new("pipe-made");
    let pipe = Pipe::create_with(dir.path(), || {
        assert_eq!(ring_all(dir.path()).unwrap(), 0);
    })
    .unwrap();
    assert_eq!(ring_all(dir.path()).unwrap(), 1);
    pipe.wait().unwrap();
}
