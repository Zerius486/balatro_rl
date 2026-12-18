export VIRTUAL_ENV := $(CURDIR)/.venv
export PATH := $(VIRTUAL_ENV)/bin:$(HOME)/.cargo/bin:$(HOME)/.local/bin:$(PATH)
export OMP_NUM_THREADS := 2
export RAYON_NUM_THREADS := 4
export CUDA_VISIBLE_DEVICES :=

.PHONY: setup build check package deploy
setup:
	uv sync --locked --all-extras --no-install-project --inexact
	uv pip install --torch-backend $(or $(TORCH_BACKEND),cpu) torch==2.14.1
	$(MAKE) build

build:
	.venv/bin/maturin develop --locked --release --uv

check: build
	cargo fmt --all --check
	cargo clippy --workspace --locked --all-targets -- -D warnings
	cargo test --workspace --locked --quiet
	.venv/bin/ruff check python tests tools
	.venv/bin/python -c "import torch, balatro_rl; print(torch.__version__)"
	.venv/bin/python -m pytest -q

package:
	python3 tools/package_colab.py

deploy: check
	python3 tools/package_colab.py --deploy
