---
name: review-engine-api-patterns
description: Recurring review checks for docs/engine-api.md and future API docs in ai-mines-rs
metadata:
  type: feedback
---

При review markdown-документации API engine (docs/engine-api.md и подобные):

1. Внутренняя согласованность фаз: если команда помечена фазой X в одной таблице, она же должна быть в столбце X в таблице фаз. Прецедент: `Save` был "any" в command-table, но "planning" в phase-table — конфликт.
2. EngineState должен быть полностью restorable через `from_state` (§16.3) — значит в struct должен быть `phase: GamePhase` и все производные поля (reachable_cells, scouted), не только primary. Если поля опущены `...` — ОК для doc, но phase/restorable-критичные поля нужно перечислить явно.
3. `remaining_ticks` — поле `ApplyResult`, НЕ событие; `AutosaveRequested` — событие в `events: Vec<EngineEvent>`. Engine не пишет в SQLite сам — только application layer.
4. Канонические списки: 15 EngineCommand, 9 EngineQuery (TASKS.md T2.2 строки 149-161) — ровно, без лишних/недостающих.
5. Balance-рекомендации (1.10 и т.п.) отделять от требований; ссылаются на BalanceConfig/T10.2.

**Why:** Повторяющиеся классы ошибок в T0.5 review (2026-06-29) — фазовая несогласованность Save и отсутствие phase в EngineState.

**How to apply:** Для каждого нового docs/*.md, описывающего API/типы engine, прогонять этот чек-лист. Связано с [[project-source-layout]].