"""Data model shared by extraction, storage, search and the UI."""
from __future__ import annotations

from dataclasses import dataclass, field


@dataclass(frozen=True)
class Param:
    name: str
    kind: str  # positional_only | positional_or_keyword | keyword_only | var_positional | var_keyword
    annotation: str | None
    default: str | None
    required: bool

    def to_dict(self) -> dict:
        return {"name": self.name, "kind": self.kind, "annotation": self.annotation,
                "default": self.default, "required": self.required}

    @classmethod
    def from_dict(cls, data: dict) -> "Param":
        return cls(data["name"], data["kind"], data.get("annotation"), data.get("default"),
                   bool(data["required"]))


@dataclass(frozen=True)
class Entry:
    path: str  # dotted public path, e.g. docker.models.containers.ContainerCollection.list
    kind: str  # function | class | method
    signature: str
    doc: str
    params: list[Param] = field(default_factory=list)

    @property
    def name(self) -> str:
        return self.path.rsplit(".", 1)[-1]

    def to_dict(self) -> dict:
        return {"path": self.path, "kind": self.kind, "signature": self.signature,
                "doc": self.doc, "params": [p.to_dict() for p in self.params]}

    @classmethod
    def from_dict(cls, data: dict) -> "Entry":
        return cls(data["path"], data["kind"], data["signature"], data.get("doc", ""),
                   [Param.from_dict(p) for p in data.get("params", [])])
