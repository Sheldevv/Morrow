; Show the run indicator next to the entry point. The `morrow-run` tag binds it
; to "Morrow: run current file" in languages/morrow/tasks.json.
(
  (function_declaration
    name: (identifier) @run)
  (#eq? @run "main")
  (#set! tag morrow-run)
)
