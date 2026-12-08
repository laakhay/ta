"""Compatibility package exposing the native TA engine bindings."""

from . import _ta_py as _native

__doc__ = _native.__doc__

for _name in dir(_native):
    if not _name.startswith("_"):
        globals()[_name] = getattr(_native, _name)
