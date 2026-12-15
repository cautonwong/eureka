#!/usr/bin/env python3
"""Launcher for the repository's original Python west (used during app record/replay)."""

import os
import sys

repo_root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(repo_root, "src"))

from west.app.main import main  # noqa: E402

if __name__ == "__main__":
    main()
