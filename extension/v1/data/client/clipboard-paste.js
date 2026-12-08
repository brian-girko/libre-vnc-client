// Paste-text preparation for the plain Latin-1 VNC clipboard path.
//
// The RFB CutText message only carries ISO 8859-1 bytes, so clipboard text
// must be reduced to that range unless the server advertised the extended
// clipboard protocol, which takes UTF-8. Characters with a well-known Latin-1
// equivalent are transliterated (typographic quotes, dashes, ellipsis, …) so
// the pasted text keeps its meaning; everything else, such as emoji and CJK,
// is dropped.

// Characters above U+00FF with a natural Latin-1 spelling.
const REPLACEMENTS = new Map(Object.entries({
  // Apostrophes and prime marks.
  '‘': "'",
  '’': "'",
  '‚': "'",
  '‛': "'",
  '′': "'",
  // Double quotes.
  '“': '"',
  '”': '"',
  '„': '"',
  '‟': '"',
  '″': '"',
  // Dashes and hyphens.
  '‐': '-',
  '‑': '-',
  '‒': '-',
  '–': '-',
  '—': '-',
  '―': '-',
  '⁃': '-',
  // Ellipsis, bullet, euro, trademark and ligatures.
  '…': '...',
  '•': '*',
  '●': '*',
  '▪': '*',
  '€': 'EUR',
  '™': '(TM)',
  'ﬁ': 'fi',
  'ﬂ': 'fl',
  // Spaces outside Latin-1 collapse to a plain space; zero-width marks go.
  // Spaces outside Latin-1 collapse to a plain space; zero-width marks go.
  '\u2000': ' ', // en quad
  '\u2001': ' ', // em quad
  '\u2002': ' ', // en space
  '\u2003': ' ', // em space
  '\u2004': ' ', // three-per-em space
  '\u2005': ' ', // four-per-em space
  '\u2006': ' ', // six-per-em space
  '\u2007': ' ', // figure space
  '\u2008': ' ', // punctuation space
  '\u2009': ' ', // thin space
  '\u200A': ' ', // hair space
  '\u202F': ' ', // narrow no-break space
  '\u205F': ' ', // medium mathematical space
  '\u3000': ' ', // ideographic space
  '\u200B': '', // zero-width space
  '\u200C': '', // zero-width non-joiner
  '\u200D': '', // zero-width joiner
  '\uFEFF': '' // byte order mark
}));

// Only quoted replacements read well inside the message; the space entries
// above are invisible, so they are never named in the status note.
const NAMED = new Set(["'", '"', '-', '...', '*', 'EUR', '(TM)', 'fi', 'fl']);

export function isLatin1Representable(text) {
  for (const character of text) {
    if (character.codePointAt(0) > 0xff) {
      return false;
    }
  }
  return true;
}

export function transliterateToLatin1(text) {
  let replaced = 0;
  let removed = 0;
  const replacedSamples = [];
  const removedSamples = [];
  let out = '';
  for (const character of text) {
    const code = character.codePointAt(0);
    if (code <= 0xff) {
      out += character;
      continue;
    }
    const replacement = REPLACEMENTS.get(character);
    if (replacement !== undefined) {
      replaced += 1;
      if (replacedSamples.length < 3) {
        replacedSamples.push(`${character}→${replacement}`);
      }
      out += replacement;
    } else {
      removed += 1;
      if (removedSamples.length < 3) {
        removedSamples.push(character);
      }
    }
  }
  return { text: out, replaced, removed, replacedSamples, removedSamples };
}

// Prepares clipboard text for the paste button. Returns the text to send plus
// a status note when the content had to be reduced to Latin-1; a null note
// means the text was sent as-is.
export function preparePasteText(text, utf8Available) {
  if (utf8Available || isLatin1Representable(text)) {
    return { text, note: null };
  }
  const {
    text: prepared,
    replaced,
    removed,
    replacedSamples,
    removedSamples
  } = transliterateToLatin1(text);
  const parts = [];
  if (replaced > 0) {
    parts.push(
      `replaced ${replaced} with Latin-1 equivalents (${replacedSamples.join(', ')})`
    );
  }
  if (removed > 0) {
    parts.push(`removed ${removed} unsupported character(s) (${removedSamples.join(', ')})`);
  }
  const note = `The server's clipboard only supports Latin-1: ${parts.join(' and ')}.`;
  return { text: prepared, note };
}
