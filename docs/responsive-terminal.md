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
