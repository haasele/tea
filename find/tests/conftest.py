import os
from pathlib import Path

# The extraction subprocess does not see pytest's `pythonpath`; give it the fixture packages.
FIXTURES = str(Path(__file__).parent / "fixtures")
os.environ["PYTHONPATH"] = FIXTURES + os.pathsep + os.environ.get("PYTHONPATH", "")
