# Building the static site

The public site runs on static files. PostgreSQL and the Rust app are used during publication. The private review interface stays out of the export.

## Build a release

Start from a complete archive including Voteview, bill metadata, related bills and the modern roll calls. See [ingestion](ingestion.md). Keep the archive and source revision fixed until the export finishes. The builder reads through multiple requests and does not take a transaction-wide snapshot.

With `DATABASE_URL` set, start the local exporter from the project root.

```sh
SPECTRUM_EXPORT=1 cargo run --release --locked -- serve-db
```

In a second shell, use Python 3.10 or later. The exporter uses the standard library and talks only to the app on port 3000.

```sh
python3 -m scripts.export_site target/public
```

Allow for a long offline build and substantial disk space. There are 90,678 map files alone, before the histories, member records and bill pages. The builder refuses to overwrite an existing release. It stages output in `target/public.building` and renames that directory after the last step succeeds. If interrupted, restart the same server on the same frozen data and run the following command.

```sh
python3 -m scripts.export_site target/public --resume
```

Resume reuses completed map files and completed stages. An interrupted stage such as bill search starts again. Use a fresh destination after changing data or code. Restart the local Rust server after rebuilding because it embeds the HTML and shared browser modules.

For a shorter integration check, use the following commands.

```sh
python3 -m scripts.export_site target/check --sample
node scripts/check_topic_parity.mjs http://127.0.0.1:3000 target/check
python3 -m http.server 8391 --bind 127.0.0.1 --directory target/check
```

Open the [118th House](http://127.0.0.1:8391/archive/spectrum/?congress=118), [a preset](http://127.0.0.1:8391/archive/spectrum/?congress=118&area=Health) and [a custom calculation](http://127.0.0.1:8391/archive/spectrum/?congress=118&area=Government+Operations+and+Politics). The sample contains only 118th passage and all-type unfiltered maps and panels, plus histories, modern topic data, presets and the shell. Other map selections and archive detail pages are incomplete. Only publish a full release.

The lower-level `python3 scripts/export_maps.py target/maps --first 1 --last 1 --all-subsets` command tests just the map grid. It produces a staging page that still uses the server for other requests.

## What the browser does

- **Unfiltered maps** use one JSON file per chamber, Congress, vote subset and orientation. All 127 nonempty subsets are published. The page knows the file path before it loads data. It starts fetching modules early and draws the map independently of group data, except on history clicks where it preserves the scroll position. After 250 ms at rest it warms adjacent views in the direction of travel first. Hidden tabs and data saver skip speculation.
- **History** uses one chamber series and one of 128 member buckets when a member is selected. Orientations share history. Groups, neighbors and historical records are independent files.
- **Topics** use precomputed passage maps and histories for Health and the surveillance/privacy example. Additional presets can be added in `scripts/static_presets.py`. An unmatched selection lazy-loads a JavaScript module worker. The worker filters packed votes, fits the selected period and any required alignment chain back to the 118th Congress, then computes history. It caches data and fits and yields between periods and diagnostic rounds. Each member has one character per roll in chronological order. A dot means no record. Starting at A, each metadata entry gets three codes for nonbinary, yes and no. The model retains the Rust bill order for fitting.
- **Member records** load annual files on demand. A text search across all years reads the matching time range. Peer comparisons intersect two sparse vote lists and aggregate the displayed years locally.
- **Bill search** looks up word and bill-number partitions, intersects postings and fetches card chunks for the top results. Exact bill numbers take priority. Static term-frequency ranking can differ from PostgreSQL proximity ranking, and unseen word forms can return different matches. Related bills and floor votes are precomputed.

## Hosting and verification

Serve the contents of the output directory at the origin root over HTTPS with directory indexes, JavaScript MIME types for `.mjs`, and gzip or Brotli for JSON, HTML, CSS and modules. Preserve query strings on directory redirects. Return real 404s for missing JSON. The worker uses Web Crypto for split diagnostics, which requires a secure context or localhost.

Deploy the whole directory atomically. URLs are stable across builds, so revalidate assets on changes or purge the previous release from the CDN. Avoid immutable caching on unversioned URLs. Keep a previous release for rollback.

Run the test suites from the repository root.

```sh
cargo test --locked
node --test tests/*.test.mjs
python3 -m unittest discover -s tests -p 'test_*.py'
```

The live parity script checks two custom selections against Rust, including member positions, evidence, variance and 13 periods of history. In a browser, stop the build server, verify deep links, and inspect the network panel for API calls. The `spectrum-map-ready` performance mark measures chart DOM construction. Measure paint separately. Targets are 1.5 seconds to a visible cold map, under 100 ms for a cached slider change and no main-thread tasks above 50 ms. Check those on throttled mobile hardware before relying on them.

## Publishing to Cloudflare

The Cloudflare build uses Workers Static Assets on `spectrums.matj.io` for the pages, browser modules, modern default maps, the member index and passage history totals. Other data is read directly from `data.spectrums.matj.io`, the public custom domain of the `spectrums-data` R2 bucket. No production Worker runs a database query or performs decompression. Browser requests to R2 use the CORS configuration in `worker/cors.json`. R2 objects have JSON content type, gzip content encoding and a one-year immutable cache lifetime. Browser caching applies even when Cloudflare returns a dynamic edge cache status.

The first release uses prefix `v1/`. For a new snapshot, **use a fresh prefix** in `worker/data.mjs`, `scripts/upload_r2.py` and `worker/upload.mjs`. Existing object names are skipped when resuming. Do not reuse a prefix for changed data. Keep the old prefix available to readers until previous clients have aged out. Use fresh staging directories and keep `wrangler.jsonc` pointed at the new web directory.

Prepare the data and frontend from a complete static export on the same filesystem. The data staging step hard-links unchanged files. Treat the source and staging trees as read-only after creation.

```sh
python3 -m scripts.r2_data target/public target/r2
python3 -m scripts.cloudflare_site target/public target/site-assets
```

The first command checks every member vote against its reconstructed shared roll call. Modern records are grouped by year, historical records by chamber and Congress. The second command adds the browser data routing module and selects the files to serve from Workers Static Assets.

The uploader runs only as a temporary Wrangler remote development session, bound to localhost and authenticated with a disposable key. **Never deploy the uploader.** Its preview binding intentionally writes to the public data bucket. Generate a fresh secret in the ignored file before each session.

```sh
python3 -c 'import secrets, os; f=os.open("worker/.dev.vars",os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600); os.write(f,("UPLOAD_KEY="+secrets.token_urlsafe(32)+"\n").encode()); os.close(f)'
bunx wrangler dev --remote --config worker/upload.jsonc --ip 127.0.0.1 --port 8789 --show-interactive-dev-session=false
```

Run the uploader in another shell. Repeating it after interruption resumes missing objects. After verification stop the preview with Ctrl+C and remove the disposable key file. The regular site deployment uses the root configuration only.

```sh
python3 -u scripts/upload_r2.py target/r2
python3 -u scripts/upload_r2.py target/r2 --verify
bunx wrangler deploy --dry-run --config wrangler.jsonc
bunx wrangler deploy --config wrangler.jsonc
```

Check the deployed homepage, both chambers, a non-default map, a historical member, a modern timeline, and bill search. Cross-origin responses must include `Access-Control-Allow-Origin: https://spectrums.matj.io`. Check them with the origin header set. For rollback, restore the prior Workers deployment while its R2 prefix remains available.
