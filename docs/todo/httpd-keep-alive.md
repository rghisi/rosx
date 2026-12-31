---
priority: low
date: 2026-12-29
trigger: connection setup dominates the server comparison, or a client needs a persistent connection
---

# http: keep-alive and more than GET

`plans/tcp-server-groundwork.md` serves `GET` with one request per connection. Keep-alive, chunked encoding, request bodies and other methods are not built.
