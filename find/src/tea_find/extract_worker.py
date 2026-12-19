"""Runs inside the extraction subprocess: imports a package and prints its public API as JSON.

Self-contained on purpose (no tea_find imports): it is executed by path in the
interpreter that has the target package installed.
"""
import importlib
import importlib.metadata
import inspect
import json
import pkgutil
import sys

MARKER = "\x00TEA-FIND-RESULT\x00"
MAX_DOC = 4000
_KINDS = {
    inspect.Parameter.POSITIONAL_ONLY: "positional_only",
    inspect.Parameter.POSITIONAL_OR_KEYWORD: "positional_or_keyword",
    inspect.Parameter.KEYWORD_ONLY: "keyword_only",
    inspect.Parameter.VAR_POSITIONAL: "var_positional",
    inspect.Parameter.VAR_KEYWORD: "var_keyword",
}


def public(name):
    return not name.startswith("_")


def version_of(root, module=None):
    try:
        dists = importlib.metadata.packages_distributions().get(root) or []
        for dist in dists:
            return importlib.metadata.version(dist)
        return importlib.metadata.version(root)
    except Exception:
        pass
    value = getattr(module, "__version__", None)
    return str(value) if value else "unknown"


def params_of(obj, drop_first):
    """(signature text, params) — never raises: unreadable signatures give ([], '(...)')."""
    try:
        sig = inspect.signature(obj)
    except (ValueError, TypeError):
        return "(...)", []
    parameters = list(sig.parameters.values())
    if drop_first and parameters and parameters[0].kind in (
        inspect.Parameter.POSITIONAL_ONLY, inspect.Parameter.POSITIONAL_OR_KEYWORD
    ):
        parameters = parameters[1:]
        sig = sig.replace(parameters=parameters)
    out = []
    for p in parameters:
        annotation = None
        if p.annotation is not inspect.Parameter.empty:
            annotation = inspect.formatannotation(p.annotation)
        has_default = p.default is not inspect.Parameter.empty
        required = not has_default and p.kind not in (
            inspect.Parameter.VAR_POSITIONAL, inspect.Parameter.VAR_KEYWORD)
        out.append({"name": p.name, "kind": _KINDS[p.kind], "annotation": annotation,
                    "default": repr(p.default) if has_default else None, "required": required})
    return str(sig), out


def doc_of(obj):
    try:
        return (inspect.getdoc(obj) or "")[:MAX_DOC]
    except Exception:
        return ""


def owned(obj, root):
    module = getattr(obj, "__module__", None)
    if not isinstance(module, str):
        module = getattr(type(obj), "__module__", "")
    return module == root or module.startswith(root + ".")


class Collector:
    def __init__(self, root):
        self.root = root
        self.entries = []
        self.seen = set()
        self.warnings = []

    def add(self, path, kind, obj, drop_first=False, params_from=None):
        signature, params = params_of(params_from or obj, drop_first)
        self.entries.append({"path": path, "kind": kind, "signature": signature,
                             "doc": doc_of(obj), "params": params})

    def walk_module(self, module, modpath):
        for name in sorted(vars(module)):
            if not public(name):
                continue
            try:
                obj = getattr(module, name)
            except Exception:
                continue
            if inspect.ismodule(obj) or id(obj) in self.seen or not owned(obj, self.root):
                continue
            if modpath != self.root and self.is_reexport(obj, modpath):
                continue  # listed once under its home module (or at the package top level)
            path = f"{modpath}.{name}"
            if inspect.isclass(obj):
                self.seen.add(id(obj))
                init = vars(obj).get("__init__")
                self.add(path, "class", obj, drop_first=init is not None,
                         params_from=init if init is not None else obj)
                self.walk_class(obj, path)
            elif inspect.isroutine(obj):
                self.seen.add(id(obj))
                self.add(path, "function", obj)
            elif callable(obj):
                self.seen.add(id(obj))
                self.add(path, "function", obj)

    def is_reexport(self, obj, modpath):
        """True when `obj` is defined in another public module of the package."""
        home = getattr(obj, "__module__", None)
        if not isinstance(home, str) or home == modpath:
            return False
        if not (home == self.root or home.startswith(self.root + ".")):
            return False
        return all(public(part) for part in home.split("."))

    def walk_class(self, cls, clspath):
        for name, member in sorted(vars(cls).items()):
            if not public(name):
                continue
            if isinstance(member, (staticmethod, classmethod)):
                func = member.__func__
                self.add(f"{clspath}.{name}", "method", func, drop_first=isinstance(member, classmethod))
            elif inspect.isfunction(member):
                self.add(f"{clspath}.{name}", "method", member, drop_first=True)


def main(argv):
    root = argv[1]
    version_only = "--version" in argv
    real_stdout = sys.stdout
    sys.stdout = sys.stderr  # imports may print; stdout carries the result only
    if version_only:
        # Installed-package metadata answers without importing (imports can be slow or hang).
        try:
            for dist in importlib.metadata.packages_distributions().get(root) or []:
                real_stdout.write(MARKER + json.dumps({"version": importlib.metadata.version(dist)}))
                real_stdout.flush()
                return 0
        except Exception:
            pass
    try:
        top = importlib.import_module(root)
    except ModuleNotFoundError as error:
        if error.name == root:
            sys.stderr.write(f"package '{root}' is not installed\n")
            return 3
        sys.stderr.write(f"importing '{root}' failed: {error!r}\n")
        return 4
    except BaseException as error:  # noqa: BLE001 - any import failure is reported
        sys.stderr.write(f"importing '{root}' failed: {error!r}\n")
        return 4
    version = version_of(root, top)
    if version_only:
        result = {"version": version}
    else:
        collector = Collector(root)
        collector.walk_module(top, root)
        if hasattr(top, "__path__"):
            names = []
            for info in pkgutil.walk_packages(top.__path__, prefix=root + ".",
                                              onerror=lambda n: collector.warnings.append(f"skipped {n}")):
                if all(public(part) for part in info.name.split(".")):
                    names.append(info.name)
            for name in sorted(names):
                try:
                    module = importlib.import_module(name)
                except BaseException as error:  # noqa: BLE001
                    collector.warnings.append(f"skipped {name}: {error!r}")
                    continue
                collector.walk_module(module, name)
        result = {"version": version, "entries": collector.entries, "warnings": collector.warnings}
    real_stdout.write(MARKER + json.dumps(result))
    real_stdout.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
