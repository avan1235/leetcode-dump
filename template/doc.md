---
title: {{ title }}
---

# {{ title }}

{% if problem %}## Problem

{{ problem }}{% endif %}

{% if note %}## Solution

{{ note }}{% endif %}

{% if code %}## Code

{% for item in code %}### {{ item.type | upper }}

```{{ item.type }}
{{ item.solution }}
```{% if not loop.last %}

{% endif %}{% endfor %}{% endif %}
