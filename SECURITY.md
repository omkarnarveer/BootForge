# Security Policy

## Scope & Elevation

BootForge performs low-level physical storage operations on Windows (partitioning, raw disk imaging, MBR bootstrap writing, and optical disc burning), so release builds embed a `requireAdministrator` UAC manifest.

Built-in safety interlocks:
- Blocks formatting or raw writes targeting the active Windows OS / boot disk (`C:` or `IsBoot`/`IsSystem`).
- Blocks non-USB internal fixed drives in the USB Creator pipeline.
- Requires explicit user confirmation dialogs before any destructive disk write.
- Inspects `EFI\BOOT\BOOTX64.EFI` Authenticode signatures prior to flashing and warns about unsigned or revoked bootloaders.

## Reporting a Vulnerability

Please open a private security advisory (or issue without exposing sensitive personal data) at:
https://github.com/omkarnarveer/BootForge/security/advisories
