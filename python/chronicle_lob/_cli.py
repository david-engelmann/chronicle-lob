"""Console script entry point for ``chronicle-cli``."""

from __future__ import annotations

import subprocess
import sys


def main() -> int:
    try:
        from . import _native  # type: ignore[attr-defined]
    except ImportError:
        from . import find_binary

        binary = find_binary()
        proc = subprocess.run([str(binary), *sys.argv[1:]], check=False)
        return proc.returncode
    return int(_native.run_cli(sys.argv))


if __name__ == "__main__":
    raise SystemExit(main())
