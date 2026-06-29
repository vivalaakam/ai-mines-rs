---
name: project-source-layout
description: ai-mines-rs source-of-truth file layout — SYSTEM.md vs REQUIREMENTS.md roles and line-citation conventions
metadata:
  type: project
---

В ai-mines-rs два нормативных markdown-источника (оба в корне репо):

- `SYSTEM.md` (571 строк) — структурированный документ с §1–§18: архитектура, модель времени, карта, клетки, работники, склады, заказы, фазы, сохранение, Rust+Bevy §16, правила для агентов §17. Нумерация sections `## N.` / `### 16.N`.
- `REQUIREMENTS.md` (124 строки) — проза-описание поведения без markdown-заголовков; строки сгруппированы по темам, соответствуют § SYSTEM.md но без явной нумерации.

**Why:** В `docs/engine-api.md` (T0.5) ссылки идут на оба файла с конкретными номерами строк (e.g. `SYSTEM.md`:68, `REQUIREMENTS.md`:109). Номера строк — load-bearing для traceability требований.

**How to apply:** При review docs/* сверяй line-citations дословно: `sed -n 'Np' SYSTEM.md` / `REQUIREMENTS.md`. SYSTEM.md содержит §16.3/§16.5 (Rust trait, persistence), REQUIREMENTS.md — поведенческие инварианты (tick boundary, phase restrictions, save-state contents). TASKS.md T2.2 даёт канонические списки команд/запросов; любые doc-таблицы вариантов должны совпадать ровно (15 команд, 9 запросов). См. [[review-engine-api-patterns]].