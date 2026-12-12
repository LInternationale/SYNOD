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

## 3. Finding and opening letters

### Design v2, reviewed for implementation

Use the existing borderless page, themed title and rule. Keep one physical row
per item and the existing two-column status slot. Emphasize the focused subject
and distinguish unread titles. Use quieter secondary text for the selected
identity, position, unread count and correspondence. At wide sizes align sender
and recipient, at intermediate widths show the most useful party, then give
narrow screens to the title. Never wrap a subject into another hit target.
Keep the four F-key actions on the penultimate row and help next to the live
status on the last row. Show different empty views for local data, a personal
filter, an inactive identity and a search with no matches.

The live TUI reads the existing Board, Profile and DeliveryQueue snapshots.
The bulletin owns row projection, search editing and rendering. Use the local
roster with an ID fallback. Retain queue, draft and publication order. Keep
draft references distinct from letter IDs. A queued letter keeps its ID when
published. Display and activation use the same row kind, including editable
failed drafts. Keep the public Bulletin, BoardRows, BoardScreen and BoardAction
interfaces. The session and mail domain have no knowledge of search.

Add an independent unread condition to the F3 selector. To and CC remain a
union. Combine that union with unread and then the search text. Show the
current scope, count and a preview of how many rows the selector admits. Hide
drafts and outgoing deliveries for personal scopes. Searching is local to the
current screen and never opens bodies or creates read receipts.

Slash opens a one-line query under the separator with a distinct insertion
cursor. Match words across the title and sender display name, case-insensitively.
Enter opens the current result, Down or Tab moves to results without opening.
Escape from editing restores the previous view. A retained query survives a
round trip to a letter. Slash edits it and Escape from results clears it.
Quick reply is available on a focused publication. Editing accepts literal r.
Use stable IDs and a persistent viewport for refresh, arrows, Home, End,
Page Up, Page Down, wheel and resizing. A primary click on a visible row
activates exactly that row. Background refresh continues during sustained input.

Test the public component on Ratatui buffers and exercise the real session in
a PTY. Verify typed routing, search cancellation, retained selections, viewport
offsets, Unicode display widths, status and action hit areas, focus, filters and
refresh with a live remote. Repeat the suite and coverage checks.

### Independent review

* Index arithmetic across filtered queue, draft and published rows can open
  the wrong copy. Represent each row with a source enum and activation target.
  Deduplicate before filtering. Never infer a row kind from a title or mark.
  Reconcile the screen by key before input as well as drawing.
* A short query may change focus or accidentally trigger reply. Separate query
  editing from the retained text, remember its original key and scroll position,
  and route printable input to the field first. A query with no results cannot
  activate a hidden row. A later identity change must clear the previous
  identity's search and selection.
* Sanitize control characters for the one-line projection only. Use grapheme
  boundaries and terminal columns for truncation, deletion and the caret.
  Reserve the right gutter before measuring subjects. Share visible bounds
  for hit testing and scrolling. Ignore clicks on the rule, gutter and blank
  space. Leave the page title, actions and footer in place while searching.
* Repeated idle timeouts reset by every keystroke can starve the sync display.
  Use a refresh deadline. Keep editor input, selection and any retained query
  across each new snapshot. Navigation and filtering must never block behind
  the session writer. A stale open should give feedback and allow a refresh.

Approved for the current terminal-only scope. Search does not cover letter
bodies or attachments. No new network endpoints, dependencies, history or
serialized state.

### Narrow display review, v3

The 30-column buffer showed a partial second action against the next shortcut.
Keep the twelve-column control width by displaying a horizontal window of
complete actions, shifting it as focus moves. Below twelve columns allow the
only visible action to use the available space. Keep every F-key working and
preserve navigation through all actions. Measure the actual footer reservation
before drawing the board. Fit complete hints in the remainder. Align address
arrows on wide screens and preserve the position of the two status columns.

Independent review found that a shifted action window could dispatch F1 for a
visible F3, or make an off-screen button unreachable by arrow. Keep original
indices on the rectangles, use explicit horizontal adjacency and test click,
Tab, Shift+Tab, arrow and shortcut paths across the window boundary. Retain
the existing shared status drawing for other screens. Test sizes below one
action, during an active sync and with long actor names. The revision passes
review and supersedes the original shared compression at narrow board widths.

Use the same delivery snapshot for rows and status during each bulletin refresh.
This removes a second queue read and per-key status requests. Keep the refresh
deadline so the footer still updates under sustained typing. Queue inspection
continues to request fresh state through its existing connection. Review
confirms this holds only presentation data until the next frame deadline and
retains the session as the sole owner of delivery state.

### Input and selector review, v4

Search accepts paste events, but the live terminal did not request bracketed
paste. A pasted line ending could open a result. Enable bracketed paste while
the bulletin owns the terminal. Keep it across refreshes and release it on
every transition away from the board, including interruption. A complete
paste edits only an active search and sanitizes line breaks. Unsupported
terminals keep their normal input behavior. Keep all other pages unchanged.

Move the F3 selector's rendering and input into the bulletin alongside the
filter. It uses the same snapshot and query for all option counts, immediate
application and a common set of rectangles for focus and clicks. The terminal
loop owns input, status and the queue. Test the page without a real TTY,
including short heights, a narrow status reservation, toggling on the last
row and a search with zero matches.

Independent review identified two lifecycle paths to protect. A refresh while
pasting must not switch paste modes. Use a single owned guard across refreshes,
with cleanup before opening a different page and during error unwinding. The
task footer can take focus without the selector moving. Suppress the active
highlight when the footer is focused. Keep filter state in the existing loop
so a page return cannot lose it. The preview describes the current local
snapshot and the next refresh can include new arrivals. Approved with these
constraints. Verify entry, search, multiline paste, normal exit and Ctrl+C
on a PTY in addition to the automated suite.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| Local list and activation | `bulletin/rows.rs` uses the roster, delivery states and stable IDs. Tests cover a draft and publication sharing a title, a failed delivery, a draft already in the queue, the publishing transition, missing names and a self-addressed letter. |
| Search without reading | `bulletin/search.rs` edits grapheme clusters. `bulletin.rs` separates a retained query from an edit and restores the previous selection on cancel. `tests/bulletin.rs` covers case, literal r, multiline paste, excluded body text, empty results and returning from a letter. |
| Consistent scopes | `bulletin/selector.rs` shares the list matcher. Buffer tests verify a query-aware count, mouse targeting after scrolling, the unread checkbox and suspended focus. `live.rs` resets local choices on an identity change. |
| Layout and controls | `bulletin/view.rs` shares list, gutter and action bounds between drawing and input. Tests exercise a zero-size canvas, double-width text, clipped names, address alignment, narrow F-key windows, click targets, keyboard paging, wheel movement and resize. |
| Responsiveness | `live.rs` shares one queue snapshot per refresh and polls even on an expired deadline before refreshing again. An isolated live HTTPS run tested search, multiline paste, the reader, an empty unread view, the filtered count and clearing a retained query. The terminal restored paste mode on page changes and Ctrl+C. |

With this build the first synchronization took 4.608 s and a restart took
4.567 s, with two network Git calls each. The restart painted in 53 ms.
Opening a cached letter took 4 ms, returning took 2 ms and applying the
unread filter took 5 ms. These independent samples include network variance.
The two blocked-fetch composer exercises still passed. No remote team writes
were needed for the live board checks.

All 74 workspace tests including seven documentation tests passed. Formatting,
diff checks and Clippy completed. Clippy reported 17 existing warnings outside
the bulletin. Nightly branch coverage reached 96.88% for bulletin.rs, 96.23%
for its view, 100% for rows, search and selector, 90.48% for tui/mod.rs and
47.64% overall. The live terminal loop remains outside the automated coverage
run (0% in live.rs). Its PTY checks are separate. The implementation follows
the reviewed scope through v4 with no interface or dependency changes.

## 4. Shortening the wait for a draft commit

### Design v2, reviewed for implementation

F1 remains interactive but a new draft still waits for a main fetch followed
by a second network call to check its destination. An edit can require a third
call to fetch the draft. Shorten preparation for save and the shared draft
preparation used by send. Keep the current receipt point, serialized writer,
identity check, branch ownership, merge checks and confirmation after push.

In the Git adapter, introduce a private preparation module. Request only main
and the exact current draft ref in one advertisement. Parse the returned names
and full object IDs into a main revision and an optional draft revision. Treat
absence of main as an error. Ensure both commits are available in the
operation's existing isolated repository before passing their coordinates
to the existing draft loader and candidate builder. Never choose the target
from an unchecked line of Git output.

For an absent draft whose main matches the local verified main ref, fetch
that ref locally. Otherwise materialize main and any existing draft together
in one remote fetch. Leave the bare cache, source branch and team main alone.
Read the team manifest at the selected main commit. Retain the comparison
against the original cloud revision and the original parent selection. If a
conflict needs a fork, inspect that operation-specific branch at the point of
use, including on retries.

Test fresh, stale and unavailable local caches, malformed and changed remote
refs, existing copies, network failure and confirmation. Use direct Git command
doubles for request counts and isolated bare repositories for actual commits,
forks, retries, send and merge behavior. Recheck the terminal with intercepted
pushes, then repeat the workspace, coverage, lint and format checks.

### Independent review

* Git can match the tail of a ref name. Reject extra, nested, duplicate,
  malformed and mixed-width advertisements. Check the same exact ref on
  post-push confirmation. Keep draft IDs and actor validation ahead of the
  listing. The listing sends no title, body or attachment bytes.
* A bare repository can include unpublished local work. A remote-supplied
  object ID is insufficient authority to reuse arbitrary local commits.
  Restrict the shortcut to an absent draft and the exact verified main ref.
  Use a local absolute directory path as a transport source, never a remote
  name from config. If the ref is stale or local transport fails, fall back
  to the normal remote. Do not change Git protocol permissions or configure
  alternates.
* A branch may advance midway through preparation. Fetch by the advertised
  full object IDs and check commit types before handing them to the caller.
  A missing object fails the attempt, preserving the existing pending intent.
  An ordinary fast-forward push must still succeed and be independently
  confirmed. Do not preselect or cache a fork's head. Keep the same logic
  for confirming existing identical content and rejecting a different team.
* Retain candidate isolation through the existing operation directory. Do
  not use mutable FETCH_HEAD for the manifest or subsequent draft reads.
  The published main check performed separately by send must stay in place.

Approved with these constraints. An isolated HTTPS sample after the initial
refresh measured 3.718 s from F1 to the local receipt before this change,
including a remote main fetch and a separate draft tip lookup. Remote pushes
in that exercise were intercepted locally.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| Reduce the calls before a receipt | `drafts/preparation.rs` lists exactly main and the current copy, parses immutable IDs and checks commit types. Command doubles verify one fetch for two advertised objects, or one local transfer for a fresh draft with matching main. |
| Preserve the verified board | The two-device test in `tests/live_client.rs` advances main between saves. The first and second commits have the right parents. The original verified ref is unchanged. The new unit tests also exercise unusable paths, a changed local ref, transfer errors and invalid advertisements. |
| Preserve safety on races | `drafts.rs` reads the manifest by ID and observes a fork only if needed. Bare repository tests insert a competing push inside the local receipt callback, reject a push to an unchanged destination and check a retry. They cover mismatched teams, authors, envelopes and attachment IDs. |
| Measure actual save latency | In the same HTTPS exercise after the initial sync, F1 to receipt took 2.390 s. With local transport deliberately unavailable it took 3.736 s and used the remote fallback. The next typed character appeared in 2 ms in both runs. These measurements end at the local receipt. |

The 84 workspace tests including docs, formatting and diff checks passed.
Clippy completed with the existing 17 warnings. Nightly measured 97.22% branch
coverage in preparation.rs, 87.50% in drafts.rs and 49.02% overall. The
implementation matches the reviewed preparation design.

A separate interrupted-publication exercise exposed an existing recovery gap
both before and after this change. A later F1 can depend on a local parent
commit which never reached the remote. On restart, the latest text was
available locally but the pending save could not publish. Address this in
the next reviewed step.

## 5. Recovering a save that depends on an unpublished parent

### Design v2, reviewed for implementation

In two isolated terminal exercises with a local bare team, the server rejected
the first draft push and a subsequent F1 was already queued. The last edit
and its frozen pending intent survived shutdown. The intent named an exact
parent commit from an earlier local receipt. On restart the remote did not
have that object, so the client could not publish the latest edit. The first
commit was still available in the earlier operation's isolated Git directory.

Keep the session's existing local receipt, pending file format, operation
keys and worker ordering. Resolve this case in the draft adapter. When a
save expects a different parent from the observed draft and content is not
already identical, distinguish an ordinary outdated edit from an unpublished
chain. Look for a missing parent in the team's existing isolated save
directories. Use only exact object IDs. Preserve the remote fallback when
the object is not available locally. Use the same logic for the draft parent
of a send. No new durable records, environment options or remote refs.

Inspect ancestry relative to the freshly observed main and draft. A remote
advance still requires a conflict copy. A chain of valid local saves extending
the observed draft can fast-forward it. An absent destination keeps the
existing deterministic conflict-copy policy. Normal push and post-push
confirmation remain unchanged. Reject any untrusted lineage before making
a candidate or publishing. Exercise offline saves with a restart, a published
parent, a remote advance during the outage, idempotent retries, and invalid
metadata, paths and parent sets. Reopen both previously failing directories
without altering their pending files. Repeat workspace and branch checks.

### Independent review

* An object ID proves content identity only. Limit local lookup to real
  save-operation directories under the current team's worktrees, each with
  its own ordinary Git directory. Use Git through the existing operations
  helper and a local absolute path. Do not trust a folder name or a working
  file as a revision. Avoid scanning on a cache hit or an ordinary save.
* An imported object can survive a failed attempt. On any parent mismatch
  check the whole chain outside the freshly advertised histories even when
  the parent object is already present. Require a linear sequence, exactly
  one parent per commit, a decoded draft operation for this team, actor and
  letter, the expected copy at the tip, and changes confined to the letter
  envelope, body and attachments. Exclude merges and unrelated histories.
  Check the draft envelope with the existing loader. Never publish on a
  verification error.
* An empty difference in ancestry usually means someone else advanced the
  draft. Do not confuse it with an outstanding local fast-forward. Only
  advance in place when an actual validated chain ends exactly at the
  observed destination. In all other cases keep the existing fork policy.
  The destination can still advance before push. Normal Git fast-forward
  checks and replay of an already uploaded identical fork remain essential.
* The adapter's decision applies before constructing the Git candidate and
  cannot itself publish, change main, or replace session data. An absent
  local base must still allow the existing remote fallback. Verify both
  client restarts, also exercise a pending send, and test failures on retry.

Approved. The recovery path adds no new storage, credentials or transport
permissions. The prior verified main and team protocol stay unchanged.

The first coverage pass exposed a test fixture race. A nonblocking read can
still report WouldBlock just after dropping a socket while other tests spawn
Git processes. Explicitly close the fixture's write half before checking EOF.
Check the specific error kinds for incomplete, malformed and failed replies.
Review confirms no production timeout, retry, framing or socket mode changes
are necessary. Retain the separate exercise with a live partial writer.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| Restore older pending edits | `drafts/recovery.rs` looks for a missing parent commit in isolated Git repositories under the team. Opening the two failing PTY fixtures unchanged published one draft each, preserved both versions in Git, cleared the pending file and left main alone. A fresh failure and restart also succeeded. |
| Preserve authority | The adapter checks the new chain, commit metadata, regular file modes, exact paths and the existing envelope. Tests reject roots, merges, discontinuities, other authors, different letters and copies, missing parents, links and unrelated paths. The wrong-copy retry still fails after import. |
| Respect other devices | `drafts.rs` permits an in-place update only for a verified chain anchored at the observed tip. Bare repository tests cover two interrupted saves with attachments, a competing update, an occupied fork, idempotent retry and sending after an interrupted first push. |
| Deterministic socket test | `transport/pending.rs` now signals shutdown of the fixture writer. Both socket tests passed in 50 repeated test processes alongside other process starts. |

All 92 offline tests including docs and the subsequent nightly coverage run
passed. Branch coverage reached 94% for recovery.rs, 90.79% for drafts.rs,
100% for pending.rs and 50.17% overall. Formatting and diff checks passed.
Clippy completed with the previous warnings. The adapter matches the reviewed
design. Recovery needs the earlier Git object to remain available on the
device or remote. It cannot reconstruct a deleted commit from newer text.

## 6. Protecting an explicit save on terminal exit

### Design v2, reviewed for implementation

With the writer deliberately paused, Ctrl+C after repeated F1 requests closed
the terminal before the latest snapshot reached the session. Only the first
title was present after releasing the writer. Protect this interval without
preventing a forced exit if the network remains unavailable.

The composer owns a fourth deferred action, quit. If there is a pending
save, the first Ctrl+C waits for all requested saves to receive local receipts.
Keep input, the visible wait state and status polling active. Esc cancels
the exit. A second Ctrl+C during that wait immediately exits. A save failure
or subsequent editing cancels the pending quit. A successful receipt with
newer unsaved edits keeps the user in the letter and offers F1. Do not save
anything implicitly. Outside a pending save, leave Ctrl+C unchanged.

Route the terminal interrupt at the boundary of the full compose interaction
so the recipient selector, references and queue cannot bypass the guard.
Keep the editor and cursor alive across the transition. Leave the host,
pending intent format, attachment inputs and normal navigation untouched.
Test clean and dirty receipts, two requests, repeated interrupts, cancellation,
save errors and terminal restoration while the writer is still blocked.

### Independent review

* A queued request exists only in the editing process until submitted. Do
  not quit just because the first receipt arrived. Carry the quit request
  into the last queued save. Allow a local editing copy with pending sync
  to satisfy the wait. An unknown or rejected reply must keep editing open.
* Waiting for a receipt must not initiate a send or discard changes made
  after F1. Replace any prior deferred action. Check for unsaved changes
  after the last receipt and give clear feedback when that cancels quitting.
  Actual edits cancel the exit immediately. Resize and mouse movement do not.
* Interruption inside a nested view must release footer focus before returning
  to the composer. A second interrupt is intentionally destructive. Describe
  the force option and keep Escape discoverable. Never delay a second
  interrupt behind a network request. The host still owns submitted work.

Approved for explicit F1 requests only. The force option, a process kill or
loss of the terminal can still abandon a request not yet handed to the host.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| Wait for the latest request | `compose/saving.rs` carries Quit across follow-up submissions. Tests cover replacement of deferred send, a second interrupt, a broken connection and a local-only acknowledgment. |
| Protect later typing | A dirty editor cancels automatic quit at the last receipt. In a PTY, cancelling, editing again and requesting exit left the newer title visible. A new F1 then saved it and quit. |
| Restore the terminal | `live.rs` catches interrupts around the full edit loop and releases queue focus. `letter_editor.rs` renders the force warning and cancellation hint. The five blocked-writer exercises covered normal exit, cancellation, forced exit, a recipient picker and the queue. The second interrupt restored the terminal before the writer was released. |

All five runs verified the expected version on disk and in an isolated bare
repository. Only the force case intentionally lost the unsubmitted version.
None sent a letter. All 94 tests including docs passed. Formatting, diff
checks and Clippy completed with 16 existing warnings. Nightly branch coverage
was 100% for saving.rs, 5.47% for letter_editor.rs, 0% for live.rs and 50.17%
overall. The interactive PTY runs are separate. No change to confirmation
semantics or the session protocol. This revision supersedes the earlier
single-interrupt limitation in step 2.

## 7. Making search results legible

### Design v2, reviewed for implementation

The compact board can hide a sender or the end of a long subject while a
query still matches it. Show how a result matched without inserting extra
rows. Use the same normalized search terms for filtering and presentation.
Underline matching parts of the subject and sender, retaining the selection
background, unread bold type and the two-cell status slot. A long matching
field should show a window around the first hit with ellipses at the clipped
edges. Keep the wide address columns aligned. When compact, show a matching
sender even for a sent letter, and reserve a small name column on narrow
boards that would otherwise omit the match. Prioritize the subject at
extremely small widths. Keep the empty-query layout unchanged.

The bulletin still owns the query and visible geometry. Implement the text
projection locally, operating on visible rows only. Do not change the search
contract, selector counts, activation targets or session data. Exercise long
titles, overlapping terms, expanding case mappings, composed characters,
wide glyphs, sender-only results and selection movement in terminal buffers.

### Independent review

* Byte indices in a lowercased string cannot safely slice the original.
  Record spans in folded text and project them to whole original graphemes.
  Count terminal columns for clipping. Merge overlapping hits without
  rendering any glyph twice. Avoid highlighting placeholder text.
* A recipient, a status label or an attachment can contain the term without
  being searchable. Apply emphasis only to actual subject and author data.
  Keep the right column aligned in the wide view. Allow a compact name for
  a matching author from 24 columns up. Never reduce the marker or gutter
  reservations. Test both focused and unfocused lines.
* Parse terms once when reconciling results. Build highlights only for
  visible rows with an active query. Keep the ordinary non-search path and
  use the existing glyph iterator. Tests should assert the visible symbols,
  styles and activation IDs rather than rely on snapshots of full ANSI output.

Approved with these constraints. This is a presentation refinement to the
board, with no additional reads, data fields or runtime dependencies.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| Consistent matches | `search::Terms` supplies the same lowercase words to the row predicate and the renderer. Row tests cover matches across both fields and exclude recipients. |
| Legibility on small screens | `view/hits.rs` maps folded byte ranges to complete graphemes, clips by display width and preserves styles. Tests include overlapping terms, expanding case mappings, combining marks, emoji and widths from zero to a full title. |
| Stable geometry | `view.rs` uses the existing row area, marker and gutter. Buffer tests check author priority and selection at 23, 24, 30, 48 and 80 columns. `tests/bulletin.rs` clicks a clipped hit and checks that quick reply still targets the same letter. |

All 98 tests including seven documentation tests passed. Release build,
formatting and diff checks passed. Clippy completed with 16 existing warnings.
Nightly branch coverage was 50.73% across the workspace and 95.83–100%
across the bulletin files. The default suite does not drive the live terminal.
Eleven separately instrumented PTY processes covered 15.02% of `live.rs`,
32.03% of `letter_editor.rs` and 91.67% of `compose/saving.rs` in isolation.
These measurements are independent of the workspace totals.

The final read-only HTTPS trials displayed underlined results on both starts.
Cold and warm synchronization took 6.581 s and 4.015 s respectively, with
two network Git commands each. Warm first paint took 57 ms, opening a local
letter 4 ms and returning 2 ms. A save during startup showed pending status
in 19 ms and accepted the next character in 2 ms. The local receipt took
6.909 s. These timings are samples, not latency guarantees. The remote heads
were identical before and after the runs. All write tests used local bare
repositories or intercepted outgoing pushes. No material design deviations.

## 8. Preparing task updates from a verified revision

### Design v1, pending review

In a local PTY, submitting a completion checkbox behind a held startup fetch
produced no output for 1.718 s after a page-down key. Releasing the fetch
allowed the local commit and only then the page turn at 2.380 s. The test
recorded one startup fetch and then two more remote fetches before the push,
followed by one confirmation fetch. Address the redundant transfer here and
the reader interaction separately.

Keep the first task fetch, every authorization, event, conflict, subtask and
no-op check, and the normal fast-forward push and confirmation. Inside the Git
adapter keep the freshly fetched board and its exact revision together. The
public snapshot and published-letters APIs continue to return the same data.
Use the existing verified-main ref in the local bare cache to acquire that
commit in the task's isolated repository. Share the local source checks and
transfer with draft preparation. If local acquisition is unavailable, fetch
remote main as before. A changed remote base requires a full retry through the
existing bounded loop. Check out only the revision that passed verification.

Test the normal call sequence, missing and outdated local refs, local fetch
failure, remote errors and concurrent movement. Confirm that the parent is
correct, task changes still affect only commit metadata and repeated operations
remain idempotent. Count actual Git calls in the held-writer terminal scenario.

### Independent review and revision v2

* Reading FETCH_HEAD again after validation would silently pair the wrong
  letter data with a later revision. Return the complete verified board
  internally, including on a cache hit. Parse the full object ID before
  passing it as an argument and detach at that exact commit. A changing
  local ref cannot substitute another commit.
* Keep Git execution in `operations`. A private `git::verified` helper
  accepts a command callback for isolated transfer tests. Only absolute,
  non-symlink cache directories with an exact verified ref qualify. Require
  the expected object to be a commit after a cache transfer. A bad source is
  a miss. For drafts keep the existing single transfer by advertised IDs on
  a miss and the joint fetch for an existing draft.
* A concurrent change after the first fetch can still reject the push.
  Retry against a fresh board and re-evaluate the operation as before.
  Do not weaken the non-force push, allow a different parent, or treat the
  local receipt as remote confirmation. Exercise an absent ref in a real
  repository and verify both the fallback parent and a subsequent cache hit.

Approved for tasks and the shared verified-main transport only. No new
history, permissions, dependencies, wire messages or persistent state.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| One remote fetch before a task commit | `operations::fetch_board` keeps the revision with its data. `verified::task_base` and the draft preparer share the local transfer. The same PTY run reduced remote commands from five to four including startup, push and confirmation. |
| Cache misses | Unit tests cover invalid IDs, wrong object types, failed and moving refs, and remote errors. `tests/live_client.rs` drops only the synthetic cache ref, checks the parent and remote fallback, then proves the next change uses the restored cache. |
| Concurrent edits | The observer test in `operations.rs` publishes a peer's checklist edit between the first local commit and push. It takes two attempts. A fresh reader sees both authors and two completed items, each recorded once. |

The 102 tests including docs passed. Formatting and diff checks passed, with
16 existing warnings from Clippy. Nightly branch coverage reached 92.31% in
`verified.rs`, 100% in the draft preparer, 58.61% in the wider operations
module and 51.06% overall. The PTY still waited for a receipt before paging,
as expected for this adapter-only change. No deviations from v2.

## 9. Reading while task updates are pending

### Design v1, pending review

The reader must stay interactive before the receipt for a completion,
checklist or subtask change. Preserve Space to stage, Enter to commit the
focused change, Enter to finish the subtask picker and Escape to return.
Show which part of the operation is pending. Users can page through the
body, move focus, inspect the queue and stage more checkbox edits while
the writer waits. Never consider a later toggle to be an explicit submit.

Keep the v9 task operation, outbox and session writer. The live loop owns
the terminal, status and picker. Extract a private reader within the TUI
to own the letter, staged checkboxes, presentation, hit areas and submission
state. A small task session interface separates local submission and polling
from this logic. Its production implementation uses a dedicated PendingReply
and the existing cached queries. No new workers or background polling when
the page is closed.

When Enter submits, freeze exactly one TaskChange. While the local receipt
is outstanding, suppress repeated submits and keep staging available.
Preserve both newer input on the submitted control and edits to other
controls. On a local acknowledgment, allow further explicit submissions or
navigation while the host pushes. On a no-op acknowledgment or after push,
reconcile with the matching published letter and verified counts. On error,
stay in the reader and explain that the update is unconfirmed.

Use a compact changing notice beside the body heading. Never add or remove
body rows in response to acknowledgments. Preserve the standard page theme,
addresses, subtask names, progress gauge, attachment names, references,
scroll gutter and focused footer. Keep readable hints in the space left by
the task status. Give keyboard and mouse the same targets, including wrapped
checklist lines. Test independently of a terminal, then repeat the PTY
scenario that blocked in step 8. Also exercise a pending push, double Enter,
new checkboxes, deferred navigation, network failure and a resize.

### Independent review and revision v2

* A positional vector can panic or update a different task after refresh.
  Identify a checkbox by the manual completion target or immutable body
  line. Maintain its submitted and displayed values separately. Update only
  the submitted value when a receipt arrives. Carry outstanding choices
  across a refresh by target. Keep cached attachment names when reading
  earlier boards without that field. Retain subtask conflict detection by
  passing the original observed set.
* Publication status is shared. It can indicate when to read the cached
  board, but cannot prove a specific task was applied. Only show success
  when the matching letter reflects the submitted value. A divergent view
  or a lost receipt must not imply success. Use the verified progress counts
  until a fresh projection is available. A second request after a receipt
  supersedes the previous feedback. Do not retry in the TUI.
* Dropping an outstanding request on page exit can hide local errors and
  permit an identity change before the writer starts. Defer Escape or the
  first interrupt until the local receipt, allow cancellation and restore
  the terminal on a second interrupt. Leave immediately when only the push
  remains. Failures cancel a deferred exit. A live queue or footer must
  release focus when returning or interrupting. Poll with a bounded wait
  only while the receipt is outstanding.
* Share rendered positions with activation and reveal. Use Tab in reading
  order, Page Up and Page Down by viewport, and keep the header and status
  stable. Reserve the full footer first. Compact addresses on short screens
  before sacrificing the body. Suppress page focus when the queue footer
  owns it. Include zero size, narrow, long and wrapped lines, footer focus,
  stale results and keyboard and pointer equivalence in tests.

Approved through v2 for published letters. Draft handling, read-only delivery
previews, the session and the Git protocol remain unchanged.

### Interaction review, revision v3

The held-push test exposed an ambiguous receipt when another checkbox had
already changed. Compare displayed values with the request in flight, even
when the same checkbox has been toggled back to its original state. Tell the
reader that additional choices are still staged. Give a pending exit a
specific cancellation hint. Use shorter complete notices on narrow screens.

The shared footer only intercepted Tab at the end of a scrolled document.
Allow the reader to request footer focus on Tab from the body regardless of
scroll position. Down still scrolls to the end. Reverse traversal from the
first control must reach the footer, and a return to the page must release
the footer. Preserve the original behavior for other pages.

Independent review requires that an extra checkbox and the single submitted
checkbox are distinguishable without adding a line or changing any hit box.
Test toggling the same control twice and a different pending control. Footer
activation must cancel deferred navigation, just like intentional input on
the page. Keep input state local to this reader and use the shared queue
and its existing focus hooks. Approved with these constraints.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| Responsive updates | `live::TaskClient` sends the existing background task over one dedicated connection. The reader polls it between events. With the startup writer held, the terminal showed a pending state in 23 ms, then paged in 5 ms. It previously showed nothing until the hold ended. Double Enter produced exactly one event. |
| Accurate staging | `reader.rs` tracks completion and each body line independently. Tests cover toggling back during submission, preserving other choices, no-op replies, mismatched letters and line changes. Subtask changes keep the observed set. The adapter obtains counts from the verified projection. |
| Stable display | `reader/view.rs` puts notices in the body heading, shortens addresses for low heights, reuses line bounds and prioritizes whole hints. Buffer tests check theme, inactive focus, wrap, click targets, zero size, scroll, attachments and references. A PTY resized during a push retained a new staged change. |
| Navigation and recovery | The live client entered the queue via Tab mid-document and returned to the same text. Tests and PTY runs covered cancelling return, leaving or quitting at the receipt, forcing exit, and interrupts inside the queue. A simulated failed fetch kept the reader open with an unconfirmed notice. Restarting online delivered the one pending checklist edit exactly once. |

All 114 tests including seven documentation tests passed. Formatting,
diff checks and the release build passed. Clippy completed with 15 existing
warnings. Nightly branch coverage was 95.83% in the reader model, 96.59% in
the view, 90.48% in `tui/mod.rs` and 55.82% overall. The standard suite does
not launch the interactive loop. Separately, 18 instrumented PTY processes
covered 21.38% of `live.rs` and 32.03% of `letter_editor.rs`. The harness
now waits for the test result and reaps the process before restarting, fixing
a false timeout when both reads of the process status raced a clean exit.

Final HTTPS trials on this revision took 5.118 s cold and 3.591 s warm for
synchronization, with two remote commands each. Warm first paint took 63 ms
and opening a local letter took 3 ms. During startup a save notice took 27 ms,
the next edit took 2 ms and the local commit receipt arrived at 7.112 s.
The test intercepted the outgoing push, checked the exact text stored locally
and confirmed the later edit was still present. Remote branches were unchanged.
The reader follows v3. Further edits require their own explicit submission
and leaving discards unsubmitted checkbox choices.

## 10. Responsive workspace requests

### Design v1, pending review

The workspace still performs network-backed calls on its input loop. A PTY
with a held startup fetch showed zero output after Save, Submit and Get updates
followed by Tab. Holding the writer for about one second gave first feedback
after 1.782 s, 1.657 s and 1.588 s respectively. Keep the tree navigable,
make progress and its target visible immediately, and keep updates and shared
publication subject to the existing confirmation rules.

The TUI owns one outstanding workspace operation per page. A private module
maps a request to a typed step, its original tagged space and one dedicated
session ticket. Keep using the shared host and writer. Save uses the existing
background route with its local receipt. Submit, save and submit, preview,
apply and defer use the ordinary route with the original reply boundary.
Never declare publication before remote confirmation. Preserve the current
terminal handoff for a user-selected merge tool.

Use the already configured state and work roots, including from preferences.
The workspace loop owns the tree, focus, keyboard and mouse, queue and dialogs.
Poll the single-use reply between inputs. Keep the tree snapshot while waiting
and refresh the listing after a result. Allow navigation and queue access
but prevent overlapping commands and mode changes. Display feedback with
the original workspace even if the user moved. Name the target in follow-up
prompts. Save and Submit still reads the working directory when the writer
prepares the operation. Do not invent a new file snapshot or sync mode.

Test all request and reply pairs with a controllable session, plus transport
errors, changed focus, cancellation and short screens. Use an isolated PTY
to hold a startup fetch, submit and preview changes, inspect the queue,
switch selections and verify the exact target on disk and in Git. Exercise
the existing workspace merge, recovery and stale-plan tests.

### Independent review and revision v2

* Do not derive a follow-up request from the new cursor. Move the original
  space together with the receipt into each review. Submit a confirmed
  follow-up on that same target. Reject an unexpected reply and keep the
  workspace open on error. The merge tool alone needs exclusive use of the
  terminal. Preserve the existing foreground handoff and conflict loop.
* While the session owns a write, Escape or the first interrupt requests
  navigation after the receipt. A second interrupt can force exit. Other
  deliberate input resumes browsing. Do not silently resolve a conflict.
  On a dirty response, a deferred exit is cancellation of the optional
  save-and-submit. An unapproved preview can be abandoned immediately. It
  may finish refreshing the cache, but the terminal must never apply it.
* Polling and refreshing are separate. Do not rescan the tree every time
  the short receipt timer fires. Keep movement and queue access working.
  Identify the operation and space in the feedback line and dim unavailable
  actions. Prevent new writes and mode changes until the receipt.
* The existing static help area can clip file names in a long preview.
  Give the preview a dedicated scrollable view in the workspace module.
  Show the original target, counts, all candidate paths and visible conflict
  markers. Use the same bounds for buttons and their mouse targets. Default
  to cancel. Suppress Apply entirely when any conflict exists and pass only
  the intact, confirmed preview to the existing stale-plan check. Do not
  derive file paths from rendered text. Test narrow and wrapped paths,
  scrolling, keyboard and pointer decisions and blocked activation.

Approved through v2. The application of changes and publication still wait
for authoritative session replies. The new UI does not change the wire format,
the personal branch, the team branch, or the Git adapter.

### Navigation review, revision v3

The workspace toolbar still squeezes all four labels into the available
width and the tree lacks a fast way to navigate large listings. Use the
bulletin's existing moving twelve-column action window in both places.
Move only this geometry into the shared TUI helpers. Keep the original
action indices, including the one-action preference page. Add tree paging,
Home and End and wheel motion within the tree, keeping the cursor on a
real item. Keep progress visible during movement. Fit whole hints to the
space left by the shared footer.

Independent review found two risks. Deriving identifiers from the visible
order could open a directory instead of submitting, and skipping hidden
rectangles could strand keyboard focus. Keep the original array of target
rectangles, leave hidden ones empty, and move horizontally by the logical
control number. Check existing bulletin tests unchanged. Restrict tree
movement to the list, including a zero-height page and an empty listing.
Approved for the workspace and the shared geometry only.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| Keep browsing while the writer is busy | `workspace::Workspace` polls a single `PendingReply` between inputs. The live page retains its tree and the original target. With a held startup fetch, separate PTY runs displayed Save, Submit and Get updates in 3, 11 and 5 ms. Queue access, selection and paging worked before release. Repeated activation produced no second write. |
| Preserve confirmation boundaries | The workspace state machine tests check the serialized requests, local and remote replies, deferred navigation, unexpected replies and transport failures. The isolated Git fixture confirmed that moving to a different directory before answering Save and Submit still published only the first one. |
| Review before applying | `workspace::preview` hands the original plan to Apply only after an affirmative decision. Tests cover pointer and keyboard input, wrapping and short layouts. PTY runs with 25 changed paths covered cancellation, application, a conflicting local edit and a second edit after preview. Both edits survived. |
| Keep controls aligned | `tui::action_window` supplies rectangles to the bulletin and workspace. Tests check logical indices and hidden controls. A 28-column PTY used keyboard navigation and then clicked F4. Preferences changed the selected directory's mode while startup was still in progress. |

The workspace suite passed 125 tests including seven documentation tests.
Formatting, diff checks and the release build passed. Clippy completed with
15 existing warnings. Nightly branch coverage was 92.59% in `workspace.rs`,
97.83% in `workspace/preview.rs`, 95.45% in `tui/mod.rs`, 96.36% in
`bulletin/view.rs` and 56.77% overall. The ordinary suite covers neither
`live.rs` nor `settings_tabs.rs` directly. Thirty separately instrumented
PTY processes covered 51.19% and 23.33% of those two files respectively.

Against a live HTTPS team, the workspace preview receipt took 7.435 s.
Opening the queue, returning and moving to the last entry took 1–2 ms each.
A second run left the pending preview in 2 ms and started a bulletin search.
Final cold and warm sync samples took 4.982 s and 3.805 s with two remote
commands each. Warm paint took 57 ms and opening a cached letter took 3 ms.
F1 showed pending feedback in 26 ms. A later edit appeared in 2 ms and stayed
out of the requested save. The local commit receipt took 6.992 s. The live
harness intercepted pushes and compared all remote heads before and after.
Network timings depend on the team and connection. All writes and conflict
tests used disposable local repositories.

The implementation follows v3. The interactive merge tool still owns the
terminal during manual resolution. That external tool was not launched in
these checks. The protocol, public API and Git formats are unchanged.

## 11. Replaying slow sync without a network connection

### Design v1, pending review

The earlier interactive measurements depend on a disposable test setup.
Preserve the most important regression as an opt-in Unix integration test.
Prove that input changes the visible screen while a real fetch is still
blocked. Do not make test success depend on a machine meeting a millisecond
target. Use the existing `isolated_terminal` live-client fixture, the actual
session, a temporary bare Git remote and the existing synthetic team.
Production code, Cargo dependencies, service configuration and the default
offline suite must remain independent of any terminal automation tools.

The Rust integration test invokes a Python 3 standard-library PTY driver
under `tests/terminal` with its own test executable. The driver owns the
terminal descriptors, a private scratch directory, environment and child
process for each scenario. The fixture may optionally seed one published
letter through the existing Git adapter and warm the verified board before
starting the session. Keep this switch inside the test executable.

Intercept the first main fetch after session startup with a temporary Git
wrapper on the child's PATH. Handshake over a named pipe. Retain the write
end until input has produced the expected terminal updates. Release Git,
observe completion and check the resulting references in the bare remote.
Exercise the composer, cached search and reader, queue navigation and
workspace review. Include pending requests and navigation away from their
original targets. Verify a failing driver can release the subprocess tree.

Run the new test repeatedly with synthetic state and separately under
coverage instrumentation. Run the ordinary workspace tests and nightly
branch measurement in their usual order. Document a single offline command
for maintainers and keep all private team data out of the fixture.

### Independent review and revision v2

* A plain delay can expire during startup and falsely pass against a blocking
  client. The transport publishes its endpoint before starting the sync
  worker. Arm the pipe only for the board repository's fetch after that
  endpoint exists. Require a connected pipe reader before sending keys.
  Unlink the pipe once connected and write to the open descriptor only
  after the visible changes. Bound all waits as deadlock guards.
* Avoid a second build or recursive test invocation. The opt-in test runs
  only the existing fixture by exact name in each child. Use isolated
  Python mode, a private HOME, local Git file transport, no inherited
  credential/configuration overrides and no global environment changes.
  Own the child process group, close the pipe on failure, reap the child
  and clean the scratch directory. Do not hide a missing interpreter or a
  failed child as a passing test.
* A search character echoed by the terminal is weak evidence. Open a cached
  letter, stage and submit a change, page through it, open the queue and
  return to the same text. Check exactly one completion in Git. On another
  run save multiple versions and check the final title and unchanged main.
  Abandon a pending read-only preview, submit a workspace, move the cursor
  and confirm that only the original directory reaches main.
* Screen checks must account for ANSI diff rendering. Inspect new output
  after each key sequence and use durable Git state for final assertions.
  Run a negative control in a temporary copy of the driver and check that
  it fails and releases its resources. Keep PTY coverage separate.

Approved for test code and documentation only. No network test services,
new Rust dependencies or application configuration are needed.

### Input coverage review, revision v3

The three scenarios pass, but they use a single width and never enter the
preferences tab that supplies workspace roots. Include changing the mode in
preferences and restoring it from the tree. Also keep a 28-column regression
that moves focus horizontally, clicks the exposed F4 area, navigates the tree
and leaves without changes. Use the same gate and separate temporary roots.

Independent review found a no-op mouse test could pass if the function key
were also sent. In the narrow scenario use only arrows and Tab before the
click. Require visible preview feedback and check that neither a personal
branch nor a new main tip appeared. Keep preferences on the normal-width
screen so hidden labels cannot create a false result. Approved.

### Implementation review

| Requirement | Implementation and evidence |
| --- | --- |
| Reproduce a blocked writer | `tests/live_client.rs` runs the isolated client with an optional cached letter. `tests/terminal/slow_fetch.py` gates the first board fetch over a FIFO. All four scenarios passed five consecutive runs. Each performs input and checks a screen change before releasing the writer. |
| Check real outcomes | The driver compared the exact draft title on one remote branch, counted one completion after repeated Enter, checked the reader's position after queue navigation and verified the original workspace contents after the cursor moved. The 28-column test activated F4 by mouse and checked for unintended writes. |
| Isolate failures | The first version mistook the caret drawn between successive characters for a missing title. The driver now strips that display marker and still checks the exact stored title. A deliberate failure in a disposable copy reported failure while a save was waiting. The pipe closed and the process group, socket directory and client root were all gone after cleanup. |

For an offline run with the optional PTY cases, use Git, Python 3 and an
existing Cargo dependency cache on macOS or Linux. The ordinary suite does
not require Python. The README includes the focused invocation.

```sh
cargo test --workspace --offline -- --include-ignored
cargo +nightly llvm-cov --branch --workspace --offline -- --include-ignored
```

The ordinary suite passed 125 tests. Including the opt-in test passed 126
with seven documentation tests and no skipped tests. Formatting, release
build and diff checks passed. Clippy completed with 15 existing warnings.
Nightly workspace branch coverage was 56.77% by default and 64.94% with
the PTY cases. The latter covered 41.37% in `live.rs`, 28.91% in
`letter_editor.rs` and 23.33% in `settings_tabs.rs`. The default report
excludes integration test sources. A separate LLVM export of the same
profiles covered 27 of 38 branches in `tests/live_client.rs`, including both
paths of the new fixture switch. The other fixture modes, first run and MCP,
are outside this regression. The driver follows v3. It exercises real Git
and the terminal on a controlled link without measuring network latency.
