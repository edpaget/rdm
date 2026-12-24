---
title: The HTTP boundary
kind: architecture
stages: [plan, implement, review]
scope: ["rdm-server/**", "rdm-ext-web/**", "rdm-html/**"]
reviewers: [correctness, architecture, architectural-fit]
---

### PRINCIPLE-11 — Content Negotiation at the HTTP Boundary

The server crate and the web extension serve multiple representations of the same resource based on the `Accept` header: a route declares the media types it answers in, and the server picks one of them. Clients get the format they need without separate endpoints.

- **HAL+JSON for API consumers.** `application/hal+json` responses include `_links` for discoverability and `_embedded` for related resources. Clients navigate the API through links, not hardcoded URL patterns.
- **HTML for browsers.** `text/html` responses render Askama templates. The same handler serves both formats — no separate "API" and "web" route trees.
- **RFC 9457 Problem Details for errors.** Error responses use `application/problem+json` with `type`, `title`, `status`, and `detail` fields. This gives API consumers structured, parseable errors instead of raw strings.

#### Why

Content negotiation lets one URL serve multiple consumers. A browser and a CLI tool can both `GET /projects/rdm/roadmaps` and receive the representation they understand. This eliminates URL proliferation and keeps the API surface small.
