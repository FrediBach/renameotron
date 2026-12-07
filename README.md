# renameotron

A local-first batch file renamer for **renameotron.com**, built as a working proof of concept with Vite, React, TypeScript, Tailwind CSS, and shadcn-style Radix UI components. The interface takes its cues from Dieter Rams: restrained color, clear hierarchy, and a focus on the task.

## Run it

Use Node.js 22.12 or newer.

```sh
npm install
npm run dev
```

Open the localhost URL printed by Vite. The app starts with 12 sample files; demo renames never touch your disk and can be undone. Choose **Open folder** to work with real files in desktop Chrome or Edge.

```sh
npm test       # Rename engine, filesystem safety, and UI interaction tests
npm run build # TypeScript check + production build in dist/
npm run doctor -- --verbose # React Doctor: full-project diagnostics
```

React Doctor is installed as a development dependency. The `doctor` script disables telemetry and remote scoring while retaining diagnostics. See the [React Doctor CLI reference](https://www.react.doctor/docs/reference/cli-reference) for scan options. The full-project scan currently reports no issues, without rule suppressions. Regression tests cover autocomplete selection resets, metadata dialog reopening, keyboard row actions, and clearing preview filters while preserving column preferences.

The production `dist/` folder can be served by any static host over HTTPS.

## Desktop app (macOS, in progress)

The same React app also builds as a native macOS app with [Tauri 2](https://v2.tauri.app/). It needs Rust (stable, via rustup) and the Xcode command line tools.

```sh
npm run desktop:dev    # Run the app with hot reload
npm run desktop:build  # Build renameotron.app and a DMG in src-tauri/target/release/bundle/
cd src-tauri && cargo test
```

All host access goes through the `Platform` interface in `src/lib/platform/`. The web build uses the browser's File System Access API (`browser.ts`); the desktop build (`desktop.ts`) calls native Rust commands in `src-tauri/src/commands.rs`. The app picks one at startup. The desktop app requires macOS 13.3 or later, because Tailwind CSS 4 needs Safari 16.4's WebKit.

The desktop app applies the same safety rules as the web build, with stronger guarantees:

- The web view never sees absolute paths. It refers to a picked folder by ID and to files by relative path; Rust validates every path again.
- Every operation works relative to open folder handles and never follows symlinks, so nothing outside the selected folder can be touched. Symlinked files and folders are skipped when scanning.
- Renames and copies refuse to overwrite in the same atomic system call, so a file created after the preview is never replaced.
- Sources are identified by device and inode, so a replaced file is detected even when its size and date match.
- Copy & delete uses an instant APFS clone where possible, keeps modification dates, and syncs the copy to disk before removing the original.
- Only renameotron's own commands are exposed to the web view (`src-tauri/capabilities/default.json`).

Desktop extras:

- A native menu: **Open Folder…** (⌘O), **Open Recent**, **Refresh Folder** (⌘R), **Show Folder in Finder** (⇧⌘R), **Undo Last Rename**, **Templates** (⌘T), **Activity** (⇧⌘A), and the guide (⇧⌘/). Edit shortcuts such as copy and paste work in every field.
- Drop a folder on the window to open it; dropping files opens the folder they are in.
- The preview refreshes by itself when files change on disk, keeping your search and filters.
- **Undo** reverses the last native rename with the same safety checks, and removes folders the batch created if they are still empty. Copy & delete batches are not undoable.
- **Show in Finder** in the metadata dialog. Web links open in your browser.
- The window remembers its size and position.

On the website, the **Mac app** link points to `/download`, which `vercel.json` redirects to the latest GitHub release.

`node scripts/compare-image-metadata.mjs <images…>` checks that the desktop build reads the same photo metadata as the web build.

## Deployment

Import this repository into Vercel and connect **renameotron.com** as the production domain. `vercel.json` configures the Vite framework, `npm ci`, `npm run build`, and the `dist/` output directory, plus basic security headers and immutable caching for Vite's hashed assets. The app has only the root route, so no catch-all rewrite is needed; missing assets and unknown URLs retain their 404 responses. Use Node.js 22.12 or newer in the project settings. Configuration reference: [Vercel project configuration](https://vercel.com/docs/project-configuration/vercel-json).

The initial HTML includes canonical, Open Graph, and Twitter card metadata for `https://renameotron.com/`, with a 1200 × 630 PNG social image. `public/` also contains the web app manifest, app icons, Apple touch icon, `robots.txt`, and a single-page sitemap. The manifest supports standalone display; it does not add offline support or a service worker.

To regenerate the social image and icons from the existing robot favicon, run `npm run generate:brand` and commit the generated assets. It also renders the macOS app icon (`src-tauri/app-icon.png`, on Apple's rounded-square grid) and runs `tauri icon` to build the bundle icons from it. The editable layout is in `scripts/generate-brand-assets.mjs`; Sharp is used only for asset generation and is not bundled into the app. If the production domain changes, update the URLs in `index.html`, `public/robots.txt`, `public/sitemap.xml`, and the image generator.

## What works

- Live from/to preview with configurable metadata columns, per-column sorting, combined column filters, global metadata search, and individual file selection.
- Regex101-inspired background highlighting for regex syntax, replacement references, and matched filename portions. Capture groups keep the same color across both editors and the preview, using exact regex match indices, including nested and global matches.
- Replacement metadata tokens share their background colors with the values they generate in the new-name preview (for example, `{ext}` and `jpg`). Literal text stays plain, even when it equals a metadata value.
- Keyboard metadata autocomplete and capture groups (`$1`, `$2`, `$&`, named captures); click a colored group chip to insert its reference into the replacement.
- 95 built-in templates in eight task groups, with examples of all 18 modifiers and five conditional folder recipes, plus custom templates saved in this browser. Search combines words across names, descriptions, keywords, metadata, modifier names, and patterns; category filters narrow the results further.
- **Share** copies a link that restores the find pattern, replacement, regex options, and subfolder setting. If clipboard access is unavailable, the link is shown for manual copying. The setup stays in the URL fragment; files and metadata are not included.
- Optional recursive scanning, destination subfolder creation, sequences, and stable UUIDs.
- Basic file metadata and embedded photo EXIF, processed in the browser with `exifr`.
- Chain metadata modifiers for text cleanup, number and date formatting, MIME subtypes, and missing-value fallbacks; calculated image metadata includes aspect ratios, dimensions, megapixels, and orientation.
- Choose different replacement text and folders with metadata conditions, including ordered alternatives and missing-metadata fallbacks.
- Click a file row (or focus its filename and press Enter) to inspect every supported metadata field, its value, and the corresponding naming token. Click an available token to append it to the name pattern. Missing fields are marked; sequence values follow the current selected matches.
- Explicit review before applying native rename or copy-and-delete, with partial-result reporting and downloadable session receipts.
- Responsive layout, keyboard navigation, reduced-motion support, accessible Radix dialogs, checkboxes, and switches.

No files are uploaded. There is no server, analytics, or runtime third-party network dependency. Custom naming rules and preview column preferences are saved to local storage; file handles and rename history remain in memory.

## Preview columns and search

Use **Columns** to add or remove any supported metadata field, including calculated image details, sequence numbers, and extra fields available in a file's metadata. Move columns left or right in the picker. Column choices, order, widths, and sorting are remembered in this browser; **Reset columns** restores From, To, and Size.

Drag a header edge to resize it, or focus the edge and use the arrow keys (Shift for larger steps). Double-click an edge to restore its default width. Click any column heading to cycle through ascending, descending, and original order. Numbers and dates sort by value; missing metadata stays last. Sorting and searching change only the view, so rename sequence numbers and destinations remain stable.

The search box checks names and all available metadata, including hidden columns. Combine plain words with precise filters; open **Syntax** beside the search for help and clickable examples:

```text
type:image date>2024 date<2026 size<24MB aspect:landscape
(ext:jpg OR ext:png) NOT name:copy
"summer trip" camera="Fujifilm X100VI" width>=1920
NOT has:taken
```

Spaces mean **AND**. Use uppercase `OR` for alternatives, `NOT` (or a leading `-`) for exclusions, and parentheses to group any combination. NOT binds first, then AND, then OR. Words can match different metadata fields; quote a phrase to keep its words together. Quotes also let you search literal punctuation or words such as `"OR"`. Searches ignore case.

| Filter | Meaning |
| --- | --- |
| `type:image` | Images; also `video`, `audio`, `document`, `archive`, their plurals, or a full MIME type such as `image/jpeg`. Common extensions provide a fallback when MIME metadata is unavailable. |
| `ext:jpg` | Exact extension, with or without a leading dot |
| `size<24MB` | File size comparison; `filesize` is an alias. Accepts bytes, decimal KB/MB/GB/TB, or binary KiB/MiB/GiB/TiB. Spaces are optional: `size < 24 MB`. |
| `date>2024 date<2026` | Modified during 2025. `date` is an alias for `modified`; use `taken` for photo capture dates. |
| `date:2025-06` | Modified during June 2025; dates accept `YYYY`, `YYYY-MM`, or `YYYY-MM-DD` and use UTC. |
| `aspect:landscape` | Landscape, portrait, or square; `orientation` accepts these too. Ratios such as `aspect:16:9`, `aspect:3x2`, and comparisons such as `aspect>1` use width divided by height. |
| `width>=1920 height>=1080` | Image dimensions in pixels; `megapixels` accepts numeric comparisons too |
| `name:holiday` / `name="holiday.jpg"` | Filename including extension: contains text / equals the entire name |
| `path:"Summer trip"` | Source relative path (`from` is an alias); `to` searches the proposed path or displayed status |
| `camera:"Fujifilm"` | Text within the camera metadata |
| `has:taken` | Requires a value; `NOT has:taken` finds files without it |
| `metadata.lensModel:"Summilux"` | Any available embedded metadata field, with case-insensitive field names |
| `status:ready` / `index<=10` | Preview status or selected-match sequence; `status:"no match"` and `status:excluded` are also supported |

Text filters use `:` for contains and `=` or `!=` for exact equality or inequality. Type, extension, orientation, and status match exactly with `:` too. Numeric filters accept `:`, `=`, `!=`, `<`, `<=`, `>`, and `>=`. Additional text fields are `dimensions` and `uuid`.

Dates compare whole calendar periods: `date>2024` starts in 2025, `date>=2024` includes 2024, and `date<=2025` includes all of 2025. `date:2025` and `date=2025` both match that entire year. Missing metadata never satisfies a direct comparison, including `!=`; negation can include missing values. Invalid or incomplete filters show a hint and no results until corrected.

Turn on **Filters** to enter a different contains search in each visible column, for example Camera contains `Fujifilm` and From contains `1045`. A file must match every active column filter as well as the global query. Collapsing the filters keeps them active; removing a column clears its filter. **Clear filters** restores the full view. The header checkbox selects or deselects only the visible files; renaming still applies to all selected matches, including those outside the current search.

## Naming rules

Regexes match the **filename including its extension**, not the full path. A plain replacement filename stays in the source file's folder. A replacement containing `/` is relative to the selected root folder.

| Token | Meaning |
| --- | --- |
| `{name}` | Original filename without its last extension |
| `{ext}` | Extension without the dot |
| `{index}` / `{index:3}` | Selected-match sequence, starting at 1; optional zero padding |
| `{uuid}` | UUID that remains stable while editing the preview |
| `{modified:YYYY-MM-DD}` | Filesystem modification date |
| `{taken:YYYY-MM-DD}` | Photo capture date from embedded EXIF |
| `{camera}` | EXIF camera model |
| `{width}` / `{height}` | Image dimensions when embedded metadata exposes them |
| `{dimensions}` | Width and height together, for example `6240x4160` |
| `{aspect}` | Reduced width-to-height ratio using a filename-safe separator, for example `3x2` |
| `{megapixels}` | Width × height divided by 1,000,000, rounded to two decimal places |
| `{orientation}` | `landscape`, `portrait`, or `square`, based on width and height |
| `{size}` | File size in bytes |
| `{type}` | Browser-reported MIME type; `/` becomes a folder separator |

Dates use UTC and support `YYYY`, `MM`, `DD`, `HH`, `mm`, and `ss`. EXIF timestamps often lack timezone information; the parser's interpretation is used. Missing metadata is flagged unless you supply a `default(...)` modifier. Unsupported or damaged image formats may not expose dimensions. Audio tags, PDF document properties, OS creation times, Finder tags, and extended attributes are outside this POC's scope.

For example, match `^IMG_(\d+)\.(jpg|png)$` and replace with `studio-{index|pad(3)}.{ext|lower}`. To organize by date while preserving the original filename (including files without extensions), match `^.+$` and use `{modified|date("YYYY/MM")}/$&`.

### Metadata conditions

Use `{if condition}…{else}…{end}` to choose replacement text from each file's metadata. With **Find** set to `^.+$`, this puts landscape images in a nested folder and everything else in another folder, preserving each original filename and extension:

```text
{if orientation:landscape}photos/landscape/originals/{else}photos/other/{end}$&
```

Use **Condition** beside **Modifiers** to build a condition with **When**, **Then**, and **Otherwise** fields and preview its result. The generated pattern remains editable. In **Templates**, search for `conditional` to find five ready-to-use examples, including orientation, capture date, image size, and file type routes.

Conditions use the field filters from preview search: `type:image`, `width>=3000`, `camera:"Fujifilm"`, `has:taken`, or `metadata.lensModel:"Summilux"`. Combine them with spaces or `AND`, uppercase `OR`, `NOT` (or `-`), and parentheses. Conditions ignore case in values. They read original file metadata, including the source `name` and `path`, plus the stable `uuid` and selected-match `index`. Plain search words and output fields such as `to` and `status` are not supported in conditions.

Add `{elseif condition}` for more routes. The first matching branch wins; `{else}` handles the remainder. For example:

```text
{if type:image}photos/{elseif type:document}documents/{else}other/{end}$&
{if type:image size>10MB}assets/large-images/{else}assets/other/{end}$&
{if has:taken}photos/{taken|date("YYYY/MM")}/{else}photos/undated/{end}$&
```

Each branch can contain normal text, metadata tokens, modifiers, and capture references. Only the selected branch's values are expanded, so the capture-date example can safely contain `{taken}` without a default in its first branch. Missing metadata makes a direct comparison false, including `!=`; use `has:field` to check availability or `NOT has:field` to select missing values. Negating a comparison can also match missing values.

As in search, `type:image` and `has:type` can infer a type from the extension when browser MIME metadata is missing. The `{type}` output token still uses browser MIME metadata; use `{type|mime|default("unknown")}` when that output needs a fallback. Keep each metadata token entirely inside one branch.

Every block needs `{end}`. The `{else}` branch is optional; without it, a block produces no text when none of its conditions match. Blocks can nest up to 16 levels. Invalid conditions, unclosed blocks, and malformed tokens or modifiers in any branch produce a preview error, including branches that are not selected.

Conditions choose text without changing which files are selected or matched by the find pattern. `{index}` continues across all selected matching files in the batch; each route does not start its own counter. Generated paths follow the same root-relative folder rules, destination checks, and collision checks as other replacements.

### Metadata modifiers

Append modifiers inside a token with `|`. They run from left to right, so their order matters. The existing date and index formats still work, including when followed by modifiers:

```text
{name|trim|lower|replace(" ","-")}.{ext|lower}
{modified:YYYY-MM-DD|prefix("shoot-")}-{index:3}.{ext}
{name|slug}-{size|bytes|whitespace("-")}.{ext|lower}
{camera|default("unknown-camera")|slug}-{aspect}-{megapixels|round(1)}MP.{ext}
```

| Modifier | Use |
| --- | --- |
| `lower` / `upper` / `title` | Change text casing |
| `trim` | Remove leading and trailing whitespace |
| `replace("old","new")` | Replace every occurrence of a literal string |
| `whitespace("-")` | Replace each run of whitespace with the supplied separator |
| `slug` | Remove accents and make a lowercase, dash-separated name; preserve non-Latin letters |
| `ascii` | Fold common accented Latin characters into ASCII and remove remaining non-ASCII characters |
| `prefix("photo-")` / `suffix("-edited")` | Add text before or after the value |
| `truncate(40)` | Keep the first 40 Unicode code points; accepts 0–4096 |
| `pad(3)` | Pad a value with leading zeros to at least three characters; accepts 1–128 |
| `bytes` | Format a byte count in decimal units, for example `2400000` → `2.4 MB` |
| `compact` | Abbreviate large numbers, for example `68000` → `68k` |
| `round(2)` | Round a number to at most two decimal places; accepts 0–12 |
| `mime` | Keep the MIME subtype, removing `x-` and `+` suffixes: `image/jpeg` → `jpeg`, `image/svg+xml` → `svg` |
| `default("unknown")` | Provide a fallback for unavailable or empty metadata |
| `date("YYYY-MM-DD")` | Format a date in UTC with the same fields as the existing colon syntax |

Use single or double quotes for text arguments. Quoted text can contain commas, pipes, and braces; escape quotes or backslashes with `\`, and use `\t`, `\n`, or `\uXXXX` for escaped characters. `replace(" ","-")` replaces ordinary spaces; `whitespace("-")` also handles tabs and other whitespace and collapses consecutive whitespace into one separator. Replacement text is literal: regex patterns, metadata tokens, and capture references such as `$1` are not expanded inside modifier arguments.

Put `default(...)` before the transformations you want applied to the fallback, for example `{camera|default("Unknown Camera")|slug}`. It handles unavailable source metadata (including invalid dates or calculated dimensions) and empty values, but does not hide invalid tokens, malformed arguments, or failed transformations. Zero remains a valid value.

Use `date(...)` before text modifiers to preserve the original timestamp, for example `{taken|date("YYYY-MM-DD_HH-mm-ss")|prefix("photo-")}`. A preceding text modifier or colon format has already converted the date to text. Chains support up to 32 modifiers.

Calculated image tokens require both width and height. Modifiers do not bypass destination validation: a `/` in their output creates folders, and invalid paths, reserved names, and duplicate destinations are still rejected.

## Filesystem behavior and limits

Local access requires a secure context (HTTPS or localhost), a user gesture, and directory permission. Other browsers can use the demo, but may not support the local folder picker. Native `FileSystemFileHandle.move()` availability varies; a present method is not proof that local moves work. Native failures are reported without silently switching to another method.

**Copy & delete is an explicit alternative.** It writes and closes the new file, verifies its byte length, rechecks the source, and only then deletes the source. It needs additional disk space and can change filesystem timestamps and attributes. Embedded metadata remains in the copied bytes. Verification checks length, not a content hash.

The engine blocks duplicate names, unsafe paths, missing metadata, occupied destinations, and dependent/case-only renames. Before writing, the executor rechecks the entire batch against disk, including destination directories and stale sources. A destination hidden from the current preview (for example inside an unscanned subfolder) may be rejected during this final check.

Batches are **not transactions**: execution stops at the first failure, earlier successes remain, and failed copies may leave a destination file. No automatic undo is provided for real files. The activity receipt records every attempted operation. Avoid editing the same folder in another application during a batch: the browser API provides neither an exclusive create nor an atomic “rename only if destination is absent,” so external changes between checks and writes cannot be fully prevented.

Scanning is limited to 10,000 files, 20,000 directory entries, and 32 directory levels, and stops with an error rather than silently truncating the listing. Preview regexes use the JavaScript engine on the UI thread; pathological expressions can stall the interface, so use bounded patterns on trusted filenames for this POC. Large-folder virtualization and worker-based regex timeouts are future work.

API references: [Chrome File System Access guide](https://developer.chrome.com/docs/capabilities/web-apis/file-system-access), [WHATWG move proposal](https://github.com/whatwg/fs/blob/main/proposals/MovingNonOpfsFiles.md), [exifr](https://github.com/MikeKovarik/exifr).

## Structure

- `src/App.tsx` — application workflow and responsive workspace
- `src/components/PatternInput.tsx` — highlighted inputs and autocomplete
- `src/components/ui/` — shadcn conventions with accessible Radix primitives
- `src/lib/rename.ts` — pure rename planning and validation
- `src/lib/metadata-values.ts` — shared metadata definitions and value resolution
- `src/lib/metadata-modifiers.ts` — modifier catalog, argument parsing, and transformations
- `src/lib/metadata-pattern.ts` — shared scanner for metadata tokens, conditional directives, and quoted arguments
- `src/lib/conditional-pattern.ts` — conditional block validation and branch selection
- `src/lib/metadata-condition.ts` — source metadata readers for conditions
- `src/components/ConditionPatternBuilder.tsx` — condition builder and live example
- `src/lib/filesystem.ts` — directory scanning and checked execution
- `src/lib/templates.ts` — curated template library and categories
- `src/lib/template-search.ts` — search across templates, metadata, and modifiers
- `src/components/TemplateLibrary.tsx` — grouped, searchable template picker
- `src/components/PreviewTable.tsx` — column management, resizing, and table controls
- `src/lib/preview-table.ts` — metadata column values, filtering, and stable sorting
- `src/lib/file-query.ts` — shared query parsing and typed comparisons for search and conditions
- `src/lib/file-search.ts` — preview search fields and metadata matching
- `src/components/FileSearch.tsx` — search field, syntax guide, and inline validation

The `@/` alias and `components.json` are configured for adding further shadcn components.
