"""Safety gates for screen actions."""

from aegis.safety.policy import assess, esc_triggered, private_capture_allows

__all__ = ["assess", "esc_triggered", "private_capture_allows"]
