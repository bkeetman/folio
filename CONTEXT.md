# Folio

Folio manages a library of books and keeps its catalog state and physical book files deliberately distinguishable.

## Language

**Library**:
The canonical catalog of books, metadata, covers, and known files. After Save, the Library is the source of truth even while derived file work is still running.
_Avoid_: Database, collection state

**Library membership**:
Whether Folio actively manages a book. A missing Managed file does not end membership, and removing membership does not move or delete any physical file.
_Avoid_: File existence, deletion

**Library rebuild**:
The one-time cutover that creates a new Library identity and then rescans user-confirmed book folders while preserving the physical book files. It deliberately discards the pre-domain catalog and its database-only state rather than translating legacy queues.
_Avoid_: Legacy migration, Clear Library Data

**Library workspace**:
The current discovery context of query, filters, ordering, presentation, explicit selection, and return position within the Library.
_Avoid_: Search page, filter state

The Library workspace survives leaving the books route and returning, including its return position. Only an explicit drill-down into one author, series or category starts a fresh one: from its overview or from an Inspector link. A drill-down clears query, format, status, tags, the other entity filters, Batch selection and return position, and keeps ordering and presentation, so the Result set matches what was clicked.

**Saved view**:
A named, locally stored Library workspace: query, filters, ordering and presentation, but no Batch selection or return position. Applying it replaces the current criteria. It stays dynamic: newly imported books that match appear automatically.
_Avoid_: Smart folder, collection

**Covers view**:
The calm, visual presentation of a Library workspace in which book covers are the primary browsing affordance.
_Avoid_: Grid page, card mode

**Details view**:
The compact presentation of the same Library workspace in which a result table and focused book inspection remain visible together.
_Avoid_: List page, workbench mode

**Result set**:
The books currently shown by the Library workspace after applying its query, filters, and ordering. It is distinct from the books explicitly selected for batch work.
_Avoid_: Library, selection

**Author**:
A named Library entity credited to one or more books. Creating a new Author is explicit user intent and is never inferred silently from unmatched batch text.
_Avoid_: Author string, contributor text

**Category**:
A member of Folio's controlled subject vocabulary applied to books. Categories are not user-created labels.
_Avoid_: Genre, tag

**Tag**:
A user-managed named label reused by identity across books. Tags are created through Tags management rather than implicitly from editing text.
_Avoid_: Category, free-form category

**Series position**:
A book-specific ordinal meaningful only within a Series. Setting it is individual-only; Series and Series position form one consistency group when values are removed or reverted.
_Avoid_: Batch sequence, standalone index

**Batch selection**:
The explicit set of books chosen for one batch workflow. It may include books outside the current Result set, never implicitly expands when that Result set changes, and remains fixed for the lifetime of its Edit draft.
_Avoid_: Current results, filtered books

**Batch field operation**:
An explicit instruction in an Edit draft that preserves, replaces, clears, adds, or removes a field value for every book in the Batch selection. Adding and removing values may coexist, while replacing or clearing is exclusive; blank input is never itself an operation.
_Avoid_: Bulk patch, implicit clear

**Mixed field value**:
The state in which books in a Batch selection do not share the same value for a field. It conveys variation rather than an edit and remains preserved until an explicit Batch field operation changes it.
_Avoid_: Empty value, unknown value

**Individual-only field**:
A field whose intended value must be chosen for each book separately and therefore cannot receive a Batch field operation.
_Avoid_: Unsupported field, disabled field

**Edit draft**:
The unsaved metadata and cover choices being composed for one or more books. An edit draft ends at one explicit Save or Cancel boundary.
_Avoid_: Pending change, queued change

**Draft review**:
An immutable snapshot of an Edit draft's selected fields, effective before-and-after values, and expected field values. Unrelated Library changes remain compatible, and a batch review contains independent per-book segments.
_Avoid_: Dry run, confirmation flag

**Batch Save**:
One explicit Save that evaluates and commits every book in a Batch selection independently under one Save correlation. A failed book does not reverse books already saved successfully.
_Avoid_: Batch transaction, bulk commit

**Headless Save**:
A Save invoked through CLI or MCP without the desktop interface. It uses the same Edit draft, review evidence, expected field values, idempotency, and per-book Save results as an interactive Save.
_Avoid_: Proposal apply, direct metadata update

**Domain host**:
The sole local Rust runtime that owns one Library's persistent commands, background workers, and client sessions. Desktop, CLI, and MCP are adapters to this host and never become alternate database owners.
_Avoid_: Database process, CLI database connection

**Unchanged result**:
The per-book outcome when Save finds no effective difference from the current Library. It creates no Library mutation, Library version, or File operation.
_Avoid_: No-op mutation, empty Save

**Save result**:
The durable per-book outcome of Save: Saved, Unchanged, Needs review, or Failed to save. A later File operation failure is a separate Problem and never revises a Saved result.
_Avoid_: Batch status, file task result

**Save conflict**:
A Needs review result produced when a field changed in an Edit draft also changed from its expected Library value. Unrelated concurrent field changes are incorporated without conflict.
_Avoid_: Save failure, concurrent edit error

**Conflict resolution**:
New per-field intent for a Save conflict, chosen by preserving the current Library value, applying the earlier intended value, or supplying another value against the latest Library version.
_Avoid_: Force save, overwrite conflict

**Save failure**:
A Failed to save result produced when Folio cannot commit a book's intended Library mutation for a reason other than a Save conflict.
_Avoid_: File operation failure, Problem

**Unresolved Save result**:
A Needs review or Failed to save result with an open recovery action independent of books already Saved or Unchanged. Discard closes that action without rewriting the immutable Save result.
_Avoid_: Pending change, failed batch

**Library mutation**:
A change committed to the Library by Save. It is distinct from the file operations derived from it.
_Avoid_: Change, pending change

**Library-only change**:
A Library mutation whose value cannot be embedded in a Managed file's format. It is fully Saved in the Library and schedules no unsupported File operation.
_Avoid_: Partial save, file failure

**Mutation field**:
The immutable before-and-after evidence for one field changed by a Library mutation, including the value's origin and the reason it was chosen.
_Avoid_: Current field source, change field

**Library version**:
A monotone per-book revision identifying the Library state produced by a successful effective Save.
_Avoid_: Updated time, database version

**Save correlation**:
The durable identity grouping all independent per-book results created by one explicit single-book or batch Save action.
_Avoid_: Batch transaction, queue group

**Idempotency identity**:
A caller-supplied identity scoped to one Library, Actor, and command kind that makes replaying the same accepted intent return its original result while rejecting different intent under the same identity.
_Avoid_: Request ID, operation ID

**Actor**:
The durable local identity responsible for proposal, review, and Save decisions across desktop, CLI, MCP, and their temporary sessions.
_Avoid_: Client session, connection

**Cover asset**:
An immutable, content-addressed cover image retained while it is referenced by the Library, mutation history, or a Desired file state.
_Avoid_: Cover file, current cover row

**Managed file**:
A physical book file known to the Library by a stable identity. A book may have multiple Managed files; each has its own observed path and fingerprint.
_Avoid_: File path, Library item

**Locate**:
Reconnect a missing Managed file to a new observed path only when its fingerprint proves that its identity is unchanged.
_Avoid_: Replace file, search by filename

**Replace file**:
Explicitly substitute different physical bytes for a missing Managed file by creating a new Managed-file identity for the same book and retaining the former identity as history.
_Avoid_: Locate, overwrite

**Managed-file tombstone**:
The retained identity and history of a Managed file that is no longer active. Finding its exact physical bytes does not reactivate it without explicit intent.
_Avoid_: Deleted file, missing file

**Metadata candidate**:
An ephemeral metadata or cover result returned by an external provider. It is not targeted durable intent and may be copied into an edit draft.
_Avoid_: Proposal, match, metadata change

**Metadata proposal**:
A durable, immutable, and reviewable set of field-level metadata or cover suggestions for one book at a specific Library version. Choosing its values only updates an edit draft; review decisions are recorded separately, and it is not Library state until Save.
_Avoid_: Candidate, metadata change, automatic fix

**Proposal field**:
One immutable suggested value within a metadata proposal, carrying its expected value, provenance, confidence, and independent review outcome.
_Avoid_: Change field, patch

**Metadata confidence**:
A Folio-calibrated category describing the strength of evidence for a suggested or stored value. It informs review but never grants permission to write.
_Avoid_: Provider score, trust, auto-accept

**File operation**:
A persistent unit of work that changes or reconciles physical book files. It is the common lifecycle behind automatic file tasks and confirmed destructive file operations.
_Avoid_: Change, queue entry

**Operation attempt**:
One immutable scheduler claim and execution try for a File operation, with its own worker identity, checkpoints, and result.
_Avoid_: Retry, job run

**Operation blocker**:
A current external condition, such as an absent e-reader, that keeps a queued File operation from being executable without making it a Problem.
_Avoid_: Waiting state, error

**Desired file state**:
A versioned description of the metadata, cover, location, and presence that a managed physical file should have according to the Library and any confirmed destructive file operation.
_Avoid_: Pending change, target change

**File task**:
An automatically started file operation that brings a physical book file into agreement with its desired file state, such as safely replacing bytes of the same fingerprint-validated Managed file or Device copy.
_Avoid_: Change, pending change, sync change

**Destructive file operation**:
A file operation for moving or deleting physical files, or displacing a different existing target that is not the fingerprint-validated Managed file or Device copy being updated. It requires explicit preview and confirmation before execution.
_Avoid_: File task

**Destructive confirmation**:
Immutable evidence authorizing one reviewed move, overwrite, or delete only while its exact recorded preconditions still hold.
_Avoid_: Approval flag, confirmed state

**Organizer plan**:
A reviewable set of exact copy or move destinations derived from the current Library and physical files. A successful copy adds a new Managed file while a successful move preserves the existing identity at its new path.
_Avoid_: Organizer changes, rename queue

**Device copy**:
A physical derivative of a Library file placed on a specific e-reader. It never owns Library membership or change the known path of the Library file.
_Avoid_: Synced Library file, managed source

**Recovery Bin**:
Folio-managed temporary storage for removed or replaced local book files, retained for 30 days with their Managed-file tombstones so the physical action can be restored independently of Library history.
_Avoid_: Trash, backup folder, deleted files

**Recovery copy**:
The exact prior physical version of a rewritten, replaced, or overwritten local book file held temporarily in the Recovery Bin. Expiry removes its bytes but preserves its tombstone and operation history.
_Avoid_: Backup, file undo, Library revert

**Activity**:
A user-facing projection of running or recently completed file operations. Activity describes execution but does not own or queue that work.
_Avoid_: Changes, queue

**Problem**:
A user-facing projection of a failed operation or inconsistent Library and file state that needs a concrete recovery action, such as Retry, Locate, or Reconcile.
_Avoid_: Error row, failed change

**Retry**:
Requeue the same failed File operation through a guarded state transition only after Folio has proved that the earlier attempt changed nothing and its original preconditions still hold. Execution creates a new Operation attempt without erasing prior transitions.
_Avoid_: Reapply, resume, try again

**Reconcile**:
Compare the actual file state with the desired file state after divergence or an uncertain outcome, record a conclusion for the original File operation, then resolve the difference or derive a linked new operation.
_Avoid_: Retry, force apply

**Revert**:
A new Library mutation that restores selected values from an earlier recorded state without erasing the intervening history. Each affected book is evaluated independently against its current Library version.
_Avoid_: Undo, rollback
