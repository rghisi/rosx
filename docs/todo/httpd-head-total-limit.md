---
priority: low
date: 2026-12-30
trigger: a client holds the httpd connection turn by dribbling request-head bytes
---

# httpd: a total limit for the request head

`httpd` arms a 2 s `read_timeout` per read, not for the whole request head: a client that sends one byte each 1.9 s holds the only connection turn until the head passes `http_protocol::MAX_HEAD_BYTES` (1024), which takes roughly half an hour. A total head deadline — first byte to empty line — would bound the hold; the plan asked only for the per-read timeout (`plans/tcp-server-groundwork.md`, M2).
