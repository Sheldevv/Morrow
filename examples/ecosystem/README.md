# Ecosystem demo

This project is used to demonstrate `morrow package`, `morrow inspect` and
`morrow doc`. It has a public documented function, an application entry point
and one resource.

```bash
morrow package examples/ecosystem
morrow inspect examples/ecosystem/ecosystem-demo-0.1.0.mpk --list --verify
morrow doc --json examples/ecosystem/src/main.morrow | head
```
