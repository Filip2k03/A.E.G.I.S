.PHONY: install test macos serve doctor rust dmg

install:
	bash scripts/install.sh

rust:
	cargo build --release -p aegis

test:
	cargo test --workspace
	@if [ -x .venv/bin/pytest ]; then .venv/bin/pytest; elif command -v pytest >/dev/null 2>&1; then pytest; fi

macos:
	bash scripts/build-macos.sh

dmg:
	bash scripts/build-dmg.sh

serve:
	cargo run --release -p aegis -- serve

doctor:
	cargo run -p aegis -- doctor
