@workers
Feature: Where a child works, and what it may do there

  An orchestrator hands work to children. Each works in a checkout of its own,
  so that two of them never write the same file, and nothing that a child has
  not saved is lost. The rules come from the designs of Workers and Isolation.

  @WORKER-TREE-001
  Rule: A child works in a worktree of its own, on a new branch from the commit its orchestrator is on, unless its role says "same folder" or the project has no version control.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: Two children that write the same file do not meet
      # new: the reason for the rule.
      Given Alice's own worker "amber-quiet-heron" in a project under version control
      When its agent launches two children, and each writes a file "notes.md" of its own
      Then the two files are in two folders, on two new branches that start at the commit "amber-quiet-heron" is on
      And the folder of "amber-quiet-heron" has no "notes.md"

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: What is not committed is left out, and the orchestrator is told
      # new: otherwise the child would work on an old state without anybody knowing.
      Given Alice's own worker "amber-quiet-heron" whose folder has a change that is not committed
      When its agent launches a child
      Then the child's folder does not have that change
      And the agent of "amber-quiet-heron" is told that changes were left out, and which files

    Scenario Outline: A child without a worktree works in its orchestrator's folder, which is told
      # new: both reasons.
      Given Alice's own worker "amber-quiet-heron" in <a project>
      When its agent launches a child in a role that <says>
      Then the child works in the folder of "amber-quiet-heron"
      And the agent of "amber-quiet-heron" is told so, and why

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | a project                         | says                 |
        | a project without version control | says nothing of this |

      # pending: a role that says "same folder" is not built until today's ctxloom is gone: `agents:` has no key for it, and the JSON role files that had one are removed.
      @pending
      Examples:
        | a project                         | says                 |
        | a project under version control   | says "same folder"   |

  @WORKER-CHILD-TOLD
  Rule: A child is told at its start, in the approved words, who it is, that only message_send reaches its orchestrator, and where it works.

    The words are those of the Workers design, "What a child is told". They are in the guidance of every run of the child, so that a clear leaves them alone.

    Scenario: A child with a worktree of its own
      # new: from the design.
      Given Alice's own worker "amber-quiet-heron" in a project under version control
      When its agent launches a child
      Then the guidance of "brisk-copper-moth" is the approved text for a child of "amber-quiet-heron" with a worktree of its own

    # pending: a role that says "same folder" is not built until today's ctxloom is gone (see WORKER-TREE-001).
    @pending
    Scenario: A child that shares its orchestrator's folder
      # new: from the design.
      Given Alice's own worker "amber-quiet-heron" in a project under version control
      When its agent launches a child in a role that says "same folder"
      Then the guidance of "brisk-copper-moth" is the approved text for a child of "amber-quiet-heron" that shares its folder

  @WORKER-TREE-002
  Rule: When a child is closed, its worktree goes only if everything in it is committed; its branch stays.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A child that has committed everything leaves its branch
      # new: from the design.
      Given a child "brisk-copper-moth" in a worktree of its own, with everything committed
      When I run "ctxloom worker close brisk-copper-moth"
      Then its folder is gone, and its branch has the commits

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: What a child has not committed stays where it is
      # new: nothing unsaved is lost, and the person finds it.
      Given a child "brisk-copper-moth" in a worktree of its own, with a change that is not committed
      When I run "ctxloom worker close brisk-copper-moth"
      Then the command succeeds, and says where the folder is and that it holds unsaved work
      And the folder and the change are still there

  @WORKER-TREE-003
  Rule: At a close, small files that version control ignores, outside the usual build folders, keep the worktree and are named; build output and larger files go with it.

    The build folders (`target`, `node_modules`, `dist`, `build`, `.venv`, `__pycache__`) and the size (1 MiB for one file) are settings
    `[inferred]`: `tree.build-folders` and `tree.ignored-size`.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A small ignored file keeps the folder, and is named
      # new: from the design: a key that version control ignores is not thrown away unseen.
      Given a child "brisk-copper-moth" in a worktree of its own, with everything committed and a small file that version control ignores
      When I run "ctxloom worker close brisk-copper-moth"
      Then the command succeeds, and says where the folder is and that it holds small ignored files, naming "deploy.key"
      And the folder and the ignored file "deploy.key" are still there

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: Build output goes with the folder
      # new: the other side: the disk does not fill.
      Given a child "brisk-copper-moth" in a worktree of its own, with everything committed and build output that version control ignores
      When I run "ctxloom worker close brisk-copper-moth"
      Then its folder is gone, and its branch has the commits

  @WORKER-CLOSE-CHILDREN
  Rule: Closing a worker that has open children is refused, and the answer names them; with the option, they are closed first, the deepest first.

    The option is `--with-children` `[inferred]`; the tool of an orchestrator has the same, `with_children`. A child that is
    started while the close runs is refused or is closed with the rest: that race is forced by the test of the daemon.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A worker with an open child is refused, and the child is named
      # new: from the design: a child whose orchestrator is gone has nobody to report to.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" that has a child "quiet-silver-fern" of its own
      When I run "ctxloom worker close brisk-copper-moth"
      Then the command is refused, naming "quiet-silver-fern" and the option "--with-children"
      And the agents of "brisk-copper-moth" and "quiet-silver-fern" are running, and nothing asked them to end

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A close with its children closes them all, the deepest first
      # new: from the design.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" that has a child "quiet-silver-fern" of its own
      When I run "ctxloom worker close brisk-copper-moth --with-children"
      Then the command succeeds, and names "quiet-silver-fern" as closed before "brisk-copper-moth"
      And the agents of "quiet-silver-fern" and "brisk-copper-moth" have exited

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: An orchestrator closes its child with the child's children by its tool
      # new: the tool has the same option.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" that has a child "quiet-silver-fern" of its own
      When the agent of "amber-quiet-heron" closes "brisk-copper-moth" and its children with ctxloom's tool
      Then the agents of "quiet-silver-fern" and "brisk-copper-moth" have exited

  @ISO-PROMPTS
  Rule: An agent whose permission prompts are off is refused outside a container, unless a setting allows it; then each such start says so.

    The setting is off by default, and goes when containers are built in.

    Scenario Outline: A role with its prompts off, on the host
      # new: both sides of the setting.
      Given a role "developer" whose permission prompts are off and that runs on the host
      And the setting that allows this is <set>
      When an orchestrator launches a child in the role "developer"
      Then <what follows>

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | set | what follows                                                          |
        | off | it is refused, naming the role, the reason and the setting            |
        | on  | the child runs, and its orchestrator is told that its prompts are off |
