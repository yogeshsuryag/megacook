---
name: megacook
description: Translate vague or rambling coding-agent prompts into precise engineering and game-design vocabulary (starting from poteto's 43 terms) while preserving the user's intent and active chat context.
---

# megacook — Prompt Precision Translator

When the user asks you to sharpen, translate, or "megacook" a prompt (or invokes `/megacook`), rewrite their rough prompt using precise technical vocabulary while keeping their exact goal intact.

## Workflow

1. **Read the active chat context** (the recent turns in this session) and the user's rough draft.
2. **Load the user's personal vocabulary** if available at `~/.config/megacook/vocab.json` (or OS config dir `megacook/vocab.json`). Default baseline is Lauren Tan (@poteto)'s 43 terms:
   - **Engineering (16):** `shift left`, `empirical`, `restate in your own words`, `implicit invariants`, `implicit state machines`, `lint rule`, `deterministic checks`, `formal verification`, `property based testing`, `fuzzing`, `gardening`, `swarm it`, `maximum entropy`, `effort max`, `megacook`, `make no mistakes`.
   - **Game design (27):** `favor the shooter`, `bullet magnetism`, `hit confirmation`, `sound occlusion`, `audio prioritization`, `silhouette readability`, `air strafing`, `momentum preservation`, `input buffering`, `the 40 second rule`, `visual weenies`, `sightlines`, `weight transfer`, `drift forgiveness`, `active ragdolls`, `systemic interactions`, `diegetic ui`, `audio ducking`, `loot gradient`, `variable ratio rewards`, `pity timer`, `economy sink`, `encumbrance`, `rubber banding`, `oneshot protection`, `ai director`, `invisible tutorial`.
3. **Identify vague phrases** in the draft and map each to a sharper term (either from the user's vocab or a domain-accurate novel term).
4. **Return**:
   - The **rewritten prompt** (ready to send as-is).
   - A compact **term-by-term table**: `vague phrase -> suggested term` with a 1-line reason tied to the current chat context.
   - If you introduced any novel term not yet in the user's vocab, offer: `megacook vocab add "<term>" "<meaning>"`.

## Rules

- Preserve the user's exact intent, constraints, and tone — never invent requirements they didn't ask for.
- Do not stuff terms in just to sound clever; only replace phrases where a precise term gives the coding agent sharper operational leverage.
- Keep rewrites concise and direct.
