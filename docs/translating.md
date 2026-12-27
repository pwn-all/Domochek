# Adding a language

A language is two files with sentences in them, and no code. Both are picked up by themselves when the program is built.

| File | What it holds | Without it |
|---|---|---|
| `web/src/i18n/locales/<code>.json` | every sentence of the pages, and what the hub says | the language is not offered |
| `src/assistant/lang/<code>.json` | what people say to the assistant, and its answers | the assistant answers in English |

`<code>` is what browsers call the language: `de`, `uk`, `pt-BR`.

## The pages

```sh
cd web
npm run language de      # makes locales/de.json, or brings it up to date
npm test                 # finds lost gaps and sentences that are gone
```

The key is the English sentence, the value is yours. What is empty is shown in English, so half a translation is already useful. Run the command again after an update: what you have translated stays, new sentences stand at the top, empty.

- `{name}` in curly brackets is filled in. Keep it as it is, put it where your language needs it.
- `{}` in a key is the same for messages of the hub; in the translation it is called `$1`, the second one `$2`.
- `Open|Открыть` and `Open|Открыто` are one English word with two meanings. Translate each; what stands after the line only tells which one is meant.

English and Russian stand in the code itself, next to where they are used. The language then appears in the settings and in the first setup, called as its speakers call it. Numbers, dates and names of languages come from the browser.

## The assistant

Copy `src/assistant/lang/en.json`, set `code`, and replace the words. The comments in `src/assistant/words.rs` say what each list is for. In a list

- words are separated by a space, in lower case; `ё` is written as `е`;
- `lamp*` is every word that begins so: use it for endings;
- `hot+water` needs both words, in any order.

`endings` are the endings that do not make another word of it ("kitchen's" is "kitchen"). `numbers` are the words from nought to a hundred that are not put together from others; a language that writes them as one word, such as *dreiundzwanzig*, lists them all. In `kinds`, `rooms`, `modes`, `colors` and `periods` only the words and names are translated, and the order stays: "hot water" has to come before "water". `say` holds the answers; `{}` is filled in, in this order.

`cargo test assistant` says what is missing. Add a few of your sentences to `src/assistant/tests.rs`.

The language of a sentence is the one that knows most of its words, so everybody at home may speak their own.

**Limits.** Words have to be separated by spaces, which leaves out Chinese, Japanese and Thai. Pages are laid out from left to right. Statistics are exported with Russian or English headings.

## Speech

Typing works in every language that has a file. To be spoken, a language also needs a model in `PACKS` in `src/speech/mod.rs`, with its address, size and SHA-256. The one that is there, GigaAM v4, understands Russian and English; another one of the same build (CTC, 64 mel bands, 16 kHz) needs only its line, any other also code in `src/speech/model.rs`.
