"""Seamstress Python API v1. Core processing and editor are native Rust."""
from .effects import EffectContext, run_effect
from .client import Client, WorkshopError, PreparedRequestTimeout

__all__ = ["Client", "WorkshopError", "PreparedRequestTimeout", "EffectContext", "run_effect"]
__version__ = "0.2.0"
