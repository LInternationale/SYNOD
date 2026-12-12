# A responsive bulletin and composer

SYNOD should remain usable while the shared session is synchronizing. A first
paint should use local data. Locating a letter should take few keys. Saving a
draft should leave the editor responsive and the user should know which edits
are safe. Keep the existing Git protocol, local session protocol, public Rust
API, theme and four bulletin actions. Use isolated client roots for terminal
checks. Keep repository names, contents and member data out of test artifacts.

## 1. Draft discovery during synchronization

### Design v2, reviewed for implementation

An isolated terminal run against a live HTTPS team with five already published
draft branches measured 13.124 s for the initial check and 12.260 s on restart.
The first paint took 55 ms. Opening a cached letter took 4 ms. A save initiated
at startup took 17.154 s to reach its local commit. The background check holds
the session writer for a main fetch, a draft listing, and one fetch per branch.
The composer separately waits for the writer and remote checks before getting a
local commit receipt.

Keep one serialized writer. Reduce time under it by removing redundant network
requests in the Git adapter. For each active actor, use the existing scoped
listing to get immutable draft coordinates. Parse every advertised ref and
object ID before using them. Test local availability in the team's bare cache,
fetch only missing tips in batches, and project at exactly the advertised
commits. Keep the verified main revision and draft discovery independent. The
existing comparison of sealed originals, draft ownership, copy identity and
attachment validation still governs which drafts appear. Do not add persistent
indexes or write any team refs. Keep the public discovery function and the
session's verified-main path on the same implementation.

Test parsing, empty lists, cached and missing tips, batch limits, real draft
edits, forks, attachment retrieval and sealed copies. Compare Git command counts
and PTY timings before and after. Run the workspace tests, nightly branch
coverage, formatting and diff checks at each checkpoint.

### Independent review

* Reading a shared FETCH_HEAD after a batch would apply the first tip to several
  different letters. Use full hex IDs of the same width as main, keep the
  actor/letter/copy association, fetch by validated ID without writing
  FETCH_HEAD, and require a commit object. Deduplicate downloads, never rows.
  Bound each fetch to 128 IDs to keep the argument vector small.
* Branches can change between listing and fetching. Treat the listing as one
  point in time. If a listed object becomes unavailable, fail this refresh and
  retry through normal synchronization. The session currently swallows discovery
  errors and can overwrite the last list. Propagate the error before replacing
  that list. Cached queries and pending edits remain available independently.
* Cache presence cannot prove that a draft has been sent. Keep comparing the
  frozen letter files against verified main even when a commit is already in
  the object store. Test with a sealed copy and a divergent unsent copy.
* A faster refresh alone cannot prevent a slow save from blocking input. Handle
  the editor's wait in a separate reviewed change.

The revised contract preserves Git as the only history and keeps network access
inside the existing adapter. No new dependencies or public contracts are needed.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| Avoid redundant fetches | `drafts/discovery.rs` validates the listing and checks unique commit IDs locally. Tests exercise missing objects, repeated IDs, malformed refs and 129 missing commits split across two requests. |
| Preserve independent copies | `drafts.rs::discover_at` compares the listed commit with main. The bare repository test in `tests/live_client.rs` reads a fork twice from another client and verifies FETCH_HEAD still names main. |
| Preserve the last view on failure | `session/host.rs` returns discovery errors before replacing the list. The session tests cover failure, unchanged and revised copies, stable local references and eventual publication. |
| Check actual latency | The same live fixture needed two network Git commands instead of seven. The cold run took 5.694 s and the restart 3.802 s. Cached open and return took 4 ms and 1 ms. These samples include network variation. The baseline save test stopped pushes locally. |

Formatting, diff checks and all 45 offline tests including docs passed. Nightly
branch coverage measured 100% in the discovery module, 70% in drafts.rs,
44.79% in host.rs and 40.73% overall. Existing save and session paths still
have untested branches. No deviation from the revised discovery design.

## 2. Keeping the composer editable

### Design v2, reviewed for implementation

Keep the v9 session request and its original acknowledgment point. F1 freezes
the current editor contents and submits one Background(Draft) on a dedicated
human connection to the same local host. The host continues to own the writer,
durability, retries, Git and the post-commit push. The TUI polls for the reply
between input events. It uses the normal status connection for feedback and
queue access. No additional client thread or network worker.

The session transport owns a single-use pending reply, including partial JSON
line reads. The TUI compose module owns the current draft, last acknowledged
snapshot, pending save and at most one later explicit F1 snapshot. Keep editing,
scrolling and using pickers while waiting. Coalesce repeated F1 presses to the
last requested contents. Apply only the assigned reference and cloud coordinates
to newer edits and to the next requested snapshot. Keep the acknowledged
contents separately for the existing discard check.

While waiting, Escape from the form requests a return after acknowledgment.
F2 requests the usual confirmation screen after acknowledgment. Explain that
waiting state and allow further input to resume editing. Never send without
the existing confirmation. Reserve one feedback line while needed and keep the
status footer available. No local success before a receipt or cloud success
before remote confirmation.

Exercise fragmented replies, end of stream, session failures, immediate and
late success, multiple edits, attachment and recipient changes, deferred
navigation, and unchanged exit. Verify actual PTY typing before the writer is
released and inspect the persisted draft afterward.

### Independent review

* A shared socket can mix a late receipt with a later request. Consume the
  dedicated client for one pending reply. Set nonblocking mode on its socket
  for reading, accumulate bytes until LF and reject truncated frames. Closing
  the terminal drops this reader. The session still owns accepted work.
* A receipt can arrive during a picker or after further typing. Use the returned
  contents as the saved baseline only. Rebind identity metadata before comparing
  or submitting a subsequent snapshot. Discard redundant requests that match
  this new baseline. A transport failure leaves the previous baseline and
  current edits intact, cancels dependent actions and prompts an explicit retry.
* A second F1 in the editor is still in memory until submitted. Say when it is
  waiting. Distinguish a local editing copy with a sync error from a local Git
  commit and a fully confirmed save. Leave the synchronized status to the host.
* A deferred leave must still run the dirty check. Defer opening the confirmation
  screen only, never its affirmative action. Subsequent intentional keyboard or
  mouse input cancels either deferred action. Timers and resize do not. Test
  cancellation as well as the default path. Escape from body editing retains
  its existing meaning.

This review accepts the single pending operation and one queued snapshot.
The ordinary synchronous session caller and queued letter delivery are unchanged.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| Responsive save | `transport/pending.rs` uses a separate socket and retains incomplete replies. Paired sockets test individual bytes, disconnection, malformed frames and server errors. |
| Preserve later edits | `compose/saving.rs` tracks the baseline and coalesces follow-up saves. Unit tests change the body, add and remove an attachment, and change the recipient during a save. They cover local-only, committed, confirmed and failed outcomes. |
| Safe navigation | `letter_editor.rs` handles input while polling. `live.rs` retains the discard and send prompts. Two isolated PTY runs held a Git fetch, typed and saved three versions, then deferred return or opened and cancelled confirmation. Both produced one draft with the last requested content and no send. |
| Live timing | During a cold HTTPS refresh F1 showed pending feedback in 19 ms. A subsequent Chinese character appeared in 2 ms. The local receipt arrived in 8.245 s. The stored title excluded the later character, the editor retained it, and leaving raised the discard prompt. The harness intercepted the remote push. |

The wait for remote checks and the writer still affects the time to the actual
local commit. Only the current in-flight save has been submitted to the host.
Quitting the process before a later queued snapshot is submitted can lose it.
The implementation matches the reviewed lifecycle. All 52 offline tests
including docs passed, along with formatting and diff checks. Nightly measured
100% branch coverage for the pending reader, compose and save state modules,
59.30% for transport.rs, 5.56% for letter_editor.rs, 0% for live.rs and 41.27%
overall. The separate terminal exercises are outside that coverage run.
