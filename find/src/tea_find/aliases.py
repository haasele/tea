"""CLI-term alias table and query-term expansion for the lexical stage."""
from __future__ import annotations

ALIASES: dict[str, list[str]] = {
    "ps": ["list"], "ls": ["list"], "dir": ["list"], "show": ["list", "get"], "all": ["list"],
    "rm": ["remove", "delete"], "del": ["delete", "remove"], "rmi": ["remove", "image"],
    "remove": ["delete"], "delete": ["remove"], "destroy": ["delete", "remove"], "unlink": ["remove"],
    "make": ["create"], "mk": ["create"], "mkdir": ["create"], "new": ["create"], "add": ["create"],
    "run": ["start", "create"], "launch": ["start", "run"], "start": ["run"], "boot": ["start"],
    "kill": ["stop"], "halt": ["stop"], "stop": ["kill"], "quit": ["stop"],
    "cat": ["read", "get"], "fetch": ["get", "pull"], "download": ["pull", "get"], "pull": ["get"],
    "upload": ["push", "put"], "send": ["push", "post"], "push": ["put"],
    "cp": ["copy"], "mv": ["move", "rename"], "rename": ["move"],
    "find": ["search", "get"], "grep": ["search"], "search": ["find", "list"],
    "inspect": ["get", "info"], "info": ["inspect"], "status": ["inspect", "info"],
    "log": ["logs"], "tail": ["logs"], "exec": ["run", "execute"], "execute": ["exec", "run"],
    "build": ["create", "make"], "config": ["configure", "settings"], "settings": ["config"],
    "login": ["authenticate", "auth"], "auth": ["login"], "connect": ["open", "login"],
    "close": ["disconnect"], "update": ["set", "edit"], "edit": ["update"], "change": ["update", "set"],
}


def expand_terms(terms: list[str]) -> list[str]:
    """The original terms (in order) followed by their aliases; no duplicates."""
    out: list[str] = []
    for term in terms:
        if term not in out:
            out.append(term)
    for term in list(out):
        for alias in ALIASES.get(term, []):
            if alias not in out:
                out.append(alias)
    return out
