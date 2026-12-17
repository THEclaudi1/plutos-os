# Office fidelity harness

The 30-sample corpus (`corpus/`, CC0, authored by `gen/`) and the checks that every exported
file must pass before a release.

- Regenerate the corpus: `cargo run -p pikko-fidelity-gen -- core/fidelity/corpus` (from `core/`).
  A test fails if the committed files differ from what the generator builds.
- `selftest.sh` checks `manifest.json` against `extract.py` reading the sources (needs only python3).
- Run an exporter (Docker; never on a low-disk laptop, use the remote runner):

      docker build -f core/docker/office.Dockerfile -t pikko-office .
      docker run --rm --network none -v "$PWD":/src -w /src pikko-office \
        core/fidelity/run.sh <exporter-cmd>

  `<exporter-cmd> <in> <fmt> <out> --today 2026-01-15`. `FIDELITY_FORMATS`, `FIDELITY_SAMPLES` and
  `FIDELITY_CHECKS` narrow a run. `stub-exporter.sh` must fail everything; `known-good-exporter.sh`
  copies the hand-made files in `known-good/` (made by `known-good/make.py`; PDFs are LibreOffice
  conversions of them) and passes the checks for doc-01, sheet-01 and deck-01.
- The page ranges in `manifest.json` are estimates from content size, to be tightened once the
  real exporters exist (tasks 5 to 7).
