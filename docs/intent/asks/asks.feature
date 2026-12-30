@asks
Feature: Asks: what needs the person

  A question about the work is put by a spawning worker, for itself or for one
  of its children, and the person answers it in the inbox.

  Alice is the person. "amber-quiet-heron" is her own worker, the spawning one.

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
