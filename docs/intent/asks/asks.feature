@asks
Feature: Asks: what needs the person

  A question about the work is put by a spawning worker, for itself or for one
  of its children, and the person answers it in the inbox.

  A child that does not answer stands there too, while nobody else can see to it.

  Alice is the person. "amber-quiet-heron" is her own worker, the spawning one;
  "brisk-copper-moth" is its child.

  Background:
    Given an initialized ctxloom project

  @ASK-WORK-001 @pending
  Rule: A question about the work stays open until it is answered or taken back; no time ends it.

    No turn waits for it, and the spawning worker goes on with something else.
    A permission ask is another matter: nobody answering it is declined.

    Scenario: Nobody answers for a day
      # new: from the owner's answer. A time far beyond every time that ctxloom sets for an ask.
      Given "amber-quiet-heron" has asked "which of the two designs?", and Alice has not answered
      When 24 hours pass
      Then the inbox still shows the question as open
      And "amber-quiet-heron" has not been told that it was declined

  @ASK-CHILD-001 @pending
  Rule: A child that does not answer stands in the inbox while its spawning worker rests, until that one goes on or the child is heard of again.

    The spawning worker is told that there was no answer (WORKER-ANSWER-001).
    While it rests nobody reads that, and the child's work stands still.

    Scenario Outline: The child stays silent to the end
      # new: from the owner's answer. A spawning worker that rests, and one that is at work.
      Given <the spawning worker>
      When "brisk-copper-moth" has been asked twice for its status and has not answered in the time set
      Then the inbox <shows or not> that "brisk-copper-moth" does not answer

      Examples:
        | the spawning worker                                  | shows or not  |
        | Alice has closed the terminal of "amber-quiet-heron" | shows         |
        | "amber-quiet-heron" is at work in her terminal       | does not show |

    Scenario Outline: The entry goes when somebody sees to it
      # new: one row for each way in which it ends.
      Given the inbox shows that "brisk-copper-moth" does not answer, since "amber-quiet-heron" rests
      When <what happens>
      Then the inbox no longer shows that entry

      Examples:
        | what happens                                                         |
        | Alice resumes "amber-quiet-heron"                                    |
        | the agent of "brisk-copper-moth" sends "amber-quiet-heron" a message |
        | Alice closes "brisk-copper-moth"                                     |
        | Alice dismisses the entry                                            |
