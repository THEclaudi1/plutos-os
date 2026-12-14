# Office: open, edit and save Word and Excel files

Status: implemented on `office-ooxml` (agent-mode PR 2, core half).
Crate: `core/pikko-ooxml`. App wiring: `desktop/apps/office` (Docs and Sheets).

## What the person gets

Docs opens `.docx` and Sheets opens `.xlsx`. They edit and save, and the same
file is written back. "Save as Plutos document / workbook" in the Save As
dialog writes a `.pikkodoc` / `.pikkosheet` instead and leaves the Word or
Excel file as it was. Macro files (`.docm`, `.xlsm`) and templates (`.dotx`,
`.xltx`) open read-only with a plain message and are never written. Password
protected files are refused with a plain message.

## Library choice

No office library. A focused layer over two crates already in the lock file:

- `zip` 2 (deflate only): reading, and `raw_copy_file` to copy untouched parts
  byte for byte.
- `quick-xml` 0.38: tokenising.

Reasons: the heavy crates (docx-rs, umya-spreadsheet, calamine and friends)
model a subset and rewrite the whole file, which loses what they do not model.
Pass-through is the requirement, so the XML we do not understand must stay
bytes. No new crate enters the notices file (checked with
`tools/third-party-notices.py`: every one of the 520 packages is listed).

## Pass-through

1. `Package` holds the original zip bytes. Opening checks the limits below.
2. Parts nobody changed are copied with `raw_copy_file` (compressed bytes,
   CRC, timestamps and order untouched). With no change at all, `save()`
   returns the original bytes exactly.
3. A part that is edited is parsed by a lossless DOM (`dom.rs`): element and
   attribute names with their prefixes, every `xmlns`, raw (still escaped)
   attribute values and text, comments, processing instructions, CDATA, BOM.
   Unknown elements and attributes are simply nodes we do not touch. Only tag
   spacing and quote style are normalised. DOCTYPE is refused.
4. Edits run on an in-memory copy and reach the package only at `save()`, so an
   operation either fully applies or leaves everything as it was.

Word: runs are split at the edit boundary; run properties are copied, so an
edit changes only the runs it touches. Styles, numbering, hyperlink relations
and the heading style are added only when needed.
Excel: new text is written as inline strings so `sharedStrings.xml` is not
touched; shared formulas are expanded when a member is edited; cached `<v>`
values of edited and dependent cells are recomputed by `pikko-calc`;
`fullCalcOnLoad` is set so Excel recalculates anyway; `calcChain` is dropped
only when a formula cell is removed; styles are appended, never renumbered.

## The shared model and typed operations

`DocxFile::view()` and `XlsxFile::view()` produce the Plutos `Document` and
`Workbook`, a derived view. Operations are typed (`DocOp`, `SheetOp`), written
once for the Plutos model (`ops.rs`) and once for each file format, and the
tests check that all three give the same result and the same changes.
Every operation returns before and after for each changed range
(`DocChange`) or cell (`CellChange`, including recalculated dependents).

Documents: insert text, replace a range, format a range (bold, italic,
underline, font, size, colour), insert or delete a block, insert a table row,
set a heading level, set alignment.
Sheets: set cells, add a column, set a formula, rename a sheet (also rewrites
formulas, defined names and chart references), set a number format, set a
column width.

The Office app uses the same operations on its save path: the page sends the
whole document or workbook; `sync` compares it with what was opened or last
saved and turns the difference into operations, applies them to the file, then
rebuilds the view and checks it equals what the person has. If it does not
(a change the file format path cannot express, for example editing a link), the
save is refused with "Use Save as Plutos format" and nothing is written.

## Supported

Word: paragraphs, headings (by style), bold, italic, underline, font, size,
colour, alignment, bullet and numbered lists, tables, images (PNG, JPEG;
validated), page breaks, hyperlinks. Headers, footers and comments are read
(comments are read-only) and kept.
Excel: several sheets, values, formulas (kept as formulas, evaluated by
`pikko-calc`, shared formulas expanded), number formats (including currency and
dates), column widths, merged cells (read), basic styles.

## Kept but not shown or edited

Themes, custom XML, charts, drawings, pivot tables, conditional formatting,
data validation, defined names, macros parts, tracked changes, content
controls (`sdt`), `mc:AlternateContent`, unknown elements. They survive every
save. Deleted text in tracked changes is ignored in the view.

## Not supported

- Inserting pictures into a Word file (existing pictures are kept).
- Changing a hyperlink target through the app save path.
- Editing across two paragraphs of one table cell in a single range.
- Heading 4 to 9 show as level 3 in the view (the style is untouched).
- Edits are not recorded as tracked changes.
- Renaming a sheet is refused if the file has pivot tables.
- `docProps/app.xml` is updated on rename only.
- Formulas Plutos cannot calculate stay in the file as written; the person is
  told how many on opening.

## Refusals and limits

- Macro content (`vbaProject.bin`, macro content types, `macroEnabled`):
  opens, ops and save return a read-only error. Templates likewise.
- Encrypted packages (OLE container with `EncryptedPackage`): refused,
  "password protected". Other old OLE files: "old format".
- File at most 64 MiB; at most 10,000 entries; declared unpacked size at most
  512 MiB; any part over 1 MiB with a compression ratio above 250 refused
  (zip bomb); a part is read through a hard 48 MiB cap regardless of what the
  zip header claims; XML parts at most 16 MiB (Word) or 24 MiB (Excel); unsafe
  or duplicate names refused; at most 200,000 cells; XML depth 200 and 2M nodes.
- At most 200 operations per call.

## Tests

- Fixtures (`core/pikko-ooxml/tests/fixtures`, built by `make.py`): a
  Word-like report with theme, custom XML, comments, header and footer, image,
  numbering, hyperlink; a prefix-heavy file with tracked changes and content
  controls; a budget workbook with shared formulas, cached values, merges,
  conditional formatting, validation, chart, calcChain; macro, encrypted and
  minimal files.
- No-edit round trip is byte identical; every operation followed by re-open
  checks that only the target part and cells changed; formula evaluation and
  recalculation checks; equivalence of Plutos and file results.
- Deterministic fuzz (`PIKKO_FUZZ_ROUNDS`, default 1500) mutates fixtures and
  checks open, view and ops never panic.
- `core/pikko-export/tests/ooxml_roundtrip.rs` exports all 20 fidelity-corpus
  samples to docx and xlsx and reads, edits and saves them.
- `desktop/apps/office/tests/ooxml.rs` drives the app's open and save path.
