# Localization debt for off42

**Open technical debt** · DANNIE LT · Baseline adopted 2026-12-13

Support the 20 locales defined in [EMS Handbook](https://github.com/dannie-lt/emshandbook/blob/main/src/i18n/locales.json) across all applicable user journeys. Retain any additional existing languages.

## Scope and current gaps

Initial inventory on 2026-12-13 found resources or language options for 20 of 20 locales. This counts partial translations.

Present or mapped — en, ru, tr, pl, de, fr, es, pt, ar, ja, zh-Hans, zh-Hant-TW, ko, vi, th, ms, fil, id, it, hu.

The web client lists 20 locales. Confirm zh-Hant maps to zh-Hant-TW. Verify mobile and desktop editors, menus, export and store listings separately.

## Target locales

| Code | Language | Direction |
| --- | --- | --- |
| en | English | LTR |
| ru | Русский | LTR |
| tr | Türkçe | LTR |
| pl | Polski | LTR |
| de | Deutsch | LTR |
| fr | Français | LTR |
| es | Español | LTR |
| pt | Português | LTR |
| ar | العربية | RTL |
| ja | 日本語 | LTR |
| zh-Hans | 简体中文 | LTR |
| zh-Hant-TW | 繁體中文（台灣） | LTR |
| ko | 한국어 | LTR |
| vi | Tiếng Việt | LTR |
| th | ไทย | LTR |
| ms | Bahasa Melayu | LTR |
| fil | Filipino | LTR |
| id | Bahasa Indonesia | LTR |
| it | Italiano | LTR |
| hu | Magyar | LTR |

## Completion checklist

- [ ] Map existing locale aliases without breaking saved preferences or links. Keep Simplified Chinese and Traditional Chinese for Taiwan distinct.
- [ ] Carry the chosen locale across screens, redirects, sign-in and email where applicable. Use English as the final fallback and track missing keys.
- [ ] Check terminology, plural forms, dates, times, numbers, placeholders and links with a fluent reviewer. Preserve product names, part numbers and user data.
- [ ] Test desktop and mobile layouts, long labels and Arabic right-to-left text. Keep addresses, codes and URLs readable.
- [ ] Record verified scope and remaining gaps here. Document any inapplicable checks. Only count a journey as translated after testing it end to end.
