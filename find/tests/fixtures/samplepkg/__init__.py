"""Sample package used by the tea-find tests."""


from .core import Box, list_items, remove_item




class Unreadable:
    """A callable whose signature inspect cannot read."""

    @property
    def __signature__(self):
        raise ValueError("no signature")

    def __call__(self, *args):
        return args


unreadable = Unreadable()
_hidden = 1
