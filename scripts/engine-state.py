"""The source stamp on the engine binary that scripts/engine.sh keeps for previews."""
import hashlib
import os
from pathlib import Path

INPUTS = ('src-tauri/Cargo.toml', 'src-tauri/Cargo.lock', 'src-tauri/tauri.conf.json',
          'src-tauri/crates', 'src-tauri/peer', 'src-tauri/vt', 'design/tokens.json')


def engine_state(root):
    # Hash the actual files. A Git diff can hide differences (clean filters, ignored files,
    # or assume-unchanged). Frame both names and bytes, using names relative to the checkout.
    digest = hashlib.sha256()

    def add(data):
        digest.update(len(data).to_bytes(8, 'big'))
        digest.update(data)

    def visit(path):
        if path.is_dir():
            for child in sorted(path.iterdir(), key=lambda p: p.name):
                visit(child)
        elif path.is_file():
            add(os.fsencode(path.relative_to(root).as_posix()))
            add(path.read_bytes())
        else:
            raise SystemExit(f"Cannot read engine input: {path}")

    for name in INPUTS:
        visit(root / name)
    return digest.hexdigest()


if __name__ == '__main__':
    print(engine_state(Path.cwd()))
