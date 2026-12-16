# Active implementation plans

This directory contains only work that is not complete. Plans describe intent
and sequencing; they are not guarantees that an API or platform capability is
available. Current behavior belongs in tutorials, API guides, or architecture
documents and completed plans are removed.

## Current plans

- [Widget initialization and layout benchmarks](./widget-performance-benchmark-plan.md)
  tracks the benchmark suite and remaining coverage. The initial runner measures
  construction, CPU/offscreen updates, and native startup with explicit backend
  selection and diagnostic counters; broader native/fixture/profile coverage
  remains open.
- [Widget API conventions migration](./widget-api-conventions-plan.md) moves
  the built-in widgets onto the shared builder, event, and state vocabulary in
  phases, deprecating old names along the way.
- [Cross-language bindings](./cross-language-bindings-plan.md) tracks desktop
  smoke coverage, editor-surface parity, the remaining browser JavaScript/WASM
  work, custom shader registration, and zero-copy binding composition. Native
  Python and Node/Electron alpha APIs, the packages on PyPI and npm, generated
  coverage, and CPU external-surface composition already exist.
- [HDR and wide-gamut output](./hdr-wide-gamut-display-proposal.md) tracks the
  remaining macOS EDR, Linux native-HDR, browser validation, and cross-platform
  output work. Color conversion, renderer output policies, SDR fallback,
  Windows Advanced Color, and capture diagnostics already exist. Demo browser
  configuration attempts and Windows setup-error propagation are partial
  foundations; monitor migration, failure recovery, and hardware acceptance
  remain open.

For shipped behavior, return to the [documentation index](../README.md).
