def list_items(all=False, *, limit: int = 10, name: str):
    """List items.

    >>> list_items(name="x", limit=2)
    []
    """
    return []


def remove_item(key):
    """Remove an item by key."""


def _private():
    pass


class Box:
    """A box."""

    def __init__(self, size: int):
        self.size = size

    def open(self, path: str, mode="r"):
        """Open a file inside the box."""

    def _internal(self):
        pass
