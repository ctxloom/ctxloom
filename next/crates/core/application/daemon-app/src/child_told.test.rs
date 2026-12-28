use super::*;

#[test]
fn a_child_in_a_worktree_of_its_own_is_told_the_approved_words() {
    let told = child_told(
        "brisk-copper-moth",
        "amber-quiet-heron",
        &Works::OwnTree {
            folder: "/w/brisk",
            branch: "worker/brisk",
        },
        "",
    );
    assert_eq!(
        told,
        "You are brisk-copper-moth, a child of amber-quiet-heron. Only message_send reaches amber-quiet-heron: send it your results, questions and blockers. Your plain answers reach nobody.\nYou work in /w/brisk, your own git worktree, on branch worker/brisk."
    );
}

#[test]
fn a_child_that_shares_its_orchestrators_folder_is_told_so_in_the_second_line() {
    let told = child_told(
        "brisk-copper-moth",
        "amber-quiet-heron",
        &Works::SameFolder { folder: "/w/amber" },
        "be kind",
    );
    assert_eq!(
        told,
        "You are brisk-copper-moth, a child of amber-quiet-heron. Only message_send reaches amber-quiet-heron: send it your results, questions and blockers. Your plain answers reach nobody.\nYou work in /w/amber, which you share with amber-quiet-heron.\n\nbe kind"
    );
}
