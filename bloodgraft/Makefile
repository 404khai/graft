# Blood port of Graft's radar symbol scan (measurement spike, branch bloodgraft).
# Not part of the Cargo workspace. Never merged.

BLOOD_VERSION ?= 0.0.23
BLOOD ?= $(HOME)/.blood/bin/blood
FIXTURES ?= $(HOME)/.capy/work/bloodgraft/fixtures
RUST_HARNESS = rust-harness/target/release/symbols-harness
BLOOD_BIN = build/bloodgraft

.PHONY: all test build install-blood fixtures fixtures-src bench clean

all: test build

install-blood:
	@command -v $(BLOOD) >/dev/null 2>&1 || { \
	  curl -fsSLO https://github.com/anomalyco/blood/raw/HEAD/tools/install/install.sh; \
	  sh install.sh --version $(BLOOD_VERSION); \
	  rm -f install.sh; }

test: install-blood
	$(BLOOD) test

$(BLOOD_BIN): src/*.blood package.blood
	@command -v $(BLOOD) >/dev/null 2>&1 || $(MAKE) install-blood
	mkdir -p build
	$(BLOOD) build bloodgraft.main -o $(BLOOD_BIN)

$(RUST_HARNESS): rust-harness/Cargo.toml rust-harness/src/main.rs
	cargo build --release --manifest-path rust-harness/Cargo.toml

build: $(BLOOD_BIN) $(RUST_HARNESS)

# Stock bench fixtures (tree-10k, tree-100k): plain .dat files, path-level radar only.
fixtures:
	mkdir -p $(FIXTURES)
	/workspace/graft/target/release/graft-bench fixture tree-10k $(FIXTURES)
	/workspace/graft/target/release/graft-bench fixture tree-100k $(FIXTURES)

# Source fixtures with the same file counts (rs/ts/tsx/py/go) for the symbol scan.
fixtures-src:
	mkdir -p $(FIXTURES)
	python3 gen_radar_fixture.py $(FIXTURES)/radar-10k 10000
	python3 gen_radar_fixture.py $(FIXTURES)/radar-100k 100000

bench: build
	./measure.sh scan
	./measure.sh overlaps
	./measure.sh radar

clean:
	rm -rf build rust-harness/target
