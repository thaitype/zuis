---
title: Interrupt of Grok
status: active
follows: [PRN-2, PRN-3, PRN-5]
---

The key that ends a turn of Grok is `C-c`. During a turn Grok takes no notice of Escape (measured
on 2.0.25). A ready agent is given nothing (`CORE-5`), because Grok quits on a second Ctrl+C at its
composer.
