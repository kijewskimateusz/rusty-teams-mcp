---
status: proposed
date: 2026-12-17
superseded-by:
---

# ADR 0064 — Skip the temporary app clone for managed Google Chrome

## Context

On macOS 27.0.1, Google Chrome 159 tried to hard-link its executable even
when opening only `about:blank` in a fresh profile. macOS blocked the link
and attributed the App Management warning to the app that launched Chrome.
[Chromium's clone manager](https://chromium.googlesource.com/chromium/src/+/HEAD/chrome/browser/mac/code_sign_clone_manager.mm)
creates this temporary copy to keep signature validation working while a
browser update is staged.

## Decision

Pass `--disable-features=MacAppCodeSignClone` to the Google Chrome child
for both interactive sign-in and headless sessions on macOS. Keep the
[private pipe and separate profile](0045-isolated-browser-control.md). No App
Management permission or change to the user's normal browser is needed.

## Consequences

An update staged while the session is open may require restarting the
managed browser. Chrome can still check its access to the app bundle.
When retesting a new Chrome version, compare blank launches with and
without the flag. Check for a denied `file-link` on the executable as well
as the notification, since macOS can suppress repeat notifications.
