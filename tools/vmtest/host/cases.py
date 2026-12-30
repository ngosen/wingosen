"""What the kit types. Telex in, expected text out."""

# Whole sentences for correctness. A list mixes text with named keys (vm.K).
SENTENCES = [
    (['vieetj', 'BS', 't', ' '], 'việt '),
    # Tone added after leaving the word and coming back with Backspace. The
    # word must be one Space keeps: "viêt" is no word, Space gives "vieet".
    (['hoa ', 'BS', 'f', ' '], 'hoà '),
    ('Tooi ddang gox tieengs Vieetj treen mays tinhs cuar minhf ', 'Tôi đang gõ tiếng Việt trên máy tính của mình '),
    ('nguwowif nhuwngx dduwowngf truwowngf thuowngf ', 'người những đường trường thường '),
    ('Xin chaof 123 cacs banj. ', 'Xin chào 123 các bạn. '),
    # Ngo Sen's default tone place (ModernStyle=1), as on Linux.
    ('hoaf binhf, khoong sao ', 'hoà bình, không sao '),
]

# English words the engine gives marks to come back when Space or a full stop
# ends them (Telex): "isue" -> "issue".
ENGLISH_SENTENCES = [
    ('issue office ', 'issue office '),
    ('Mowr issue nayf. ', 'Mở issue này. '),
    ('Gui office cho banj. ', 'Gui office cho bạn. '),
]

# A click between a word and its Space: the caret lands where it was, the
# text reads the same, yet the word's keys must be forgotten, as for a click
# onto an identical word elsewhere. 'CLICK' clicks the app's field below the
# text, which puts the caret at its end.
CARET_SENTENCES = [
    # Each click case follows its control: the same keys with a pause as
    # long as the click where the click goes. It must restore, or the click
    # case proves nothing.
    (['issue', 'PAUSE', ' '], 'issue '),
    (['issue', 'CLICK', ' '], 'isue '),
    (['Gui office', 'PAUSE', ' cho banj. '], 'Gui office cho bạn. '),
    (['Gui office', 'CLICK', ' cho banj. '], 'Gui ofice cho bạn. '),
    # Shift still held for '!' when the word is restored. The routes these
    # apps use do not send Backspace keys, so this is no Shift+Backspace test.
    ('issue! ', 'issue! '),
]

# Backspace back across a line break onto an identical word: in an editor
# whose document feed shows one line (Notepad++), the word above reads the
# same. Not for terminals: Enter runs the line.
LINE_SENTENCES = [
    # Control: words restore here at all.
    ('issue ', 'issue '),
    # The lock keeps the first 'isue' as shown: Enter would bring 'issue' back.
    (['issue', 'CTRL', '\n', 'issue', 'BS', 'BS', 'BS', 'BS', 'BS', ' '], 'isue '),
    # Backspace over a word and the spaces before it, onto an identical word
    # with the same 32 characters before it (arrows keep the first as typed).
    ([' ' * 32 + 'issue', 'LEFT', 'RIGHT', ' ' * 32 + 'issue'] + ['BS'] * 36 + [' '], ' ' * 32 + 'isue '),
    # Backspace over a letter two keys made ("ss" in "isue") drops both keys.
    (['issue', 'BS', 'BS', 'BS', 'h', ' '], 'ih '),
]

# Space drops keys typed after a word or splits a kept word; Backspace right
# after brings the keys back. Case 0 is the control: dropping works at all.
DROP_SENTENCES = [
    ('dduowjcd ', 'được '),
    (['dduowjcd ', 'BS'], 'đượcd'),
    ('coongty ', 'công ty '),
    # The split shown first in the same case: a plain Backspace after an
    # unsplit 'côngty ' would also leave 'côngty'.
    (['coongty ', 'coongty ', 'BS'], 'công ty côngty'),
    # Only right after the Space: a letter typed and deleted ends it.
    (['dduowjcd ', 'a', 'BS', 'BS'], 'được'),
    # A word taken back keeps its keys on the next Space.
    (['thaaysy ', 'thaaysy ', 'BS', ' '], 'thấy y thấyy '),
    (['gieefgs ', 'gieefgs ', 'BS', ' '], 'giếng giềgs '),
    # A locked start stays locked when the rest is taken back and deleted.
    (['d', 'CTRL', 'coongty ', 'BS', 'BS', 'BS', 'BS', 'BS', 'BS', 'BS', 'd', ' '], 'dd '),
]

# Chat abbreviations (ChatShorthand on). The keys kept as typed are shared by
# every app through one file, which taking back never writes: correct.py
# empties it before each app and shows it after (it should stay empty). Case 0
# is the control: abbreviations expand at all.
SHORTHAND_SENTENCES = [
    ('ko ', 'không '),
    # Shift+Space may be an editor command: left to the app. Before 'ko' is
    # taken back, so the case above is its control.
    (['ko', 'SHIFT+SPACE'], 'ko '),
    # Not inside an address: 'ae' is "anh em" at a Space.
    ('ae@x ', 'ae@x '),
    ('Ko ', 'Không '),
    ('KO ', 'KO '),
    ('dc, ', 'được, '),
    (['ko ', 'BS'], 'ko'),
    (['ko ', 'BS', ' '], 'ko '),
    # Taken back twice in a row, it still expands: keeping it as typed is a
    # choice in the settings window. Each starts on an empty field, since
    # Notepad++ leaves a word end alone while its completion list is open, as
    # it is when the abbreviation is already in the document.
    ('bme ', 'bố mẹ '),
    (['bme ', 'BS'], 'bme'),
    (['bme ', 'BS'], 'bme'),
    ('bme ', 'bố mẹ '),
    # Taken back around a use with punctuation, it still expands (Chromium
    # typed the punctuation from a preview).
    # Notepad++ fails it: 'dc' is in the document after the take-back, so
    # its completion list is open at the word ends.
    (['dc ', 'BS', ' ', 'dc, ', 'dc ', 'BS', ' ', 'dc '], 'dc được, dc được '),
]

# Enter ends the word as Space does, before the line break reaches the app.
# Needs Macros on with the table (subkey Macros, value Table) holding
# "vn<TAB>Việt Nam", and ChatShorthand on. Case 0 is the control: the macro
# expands at Space here at all. "Vn" gives "Việt Nam" with CapitalizeMacros
# on or off.
# Macro keys with symbols, with the table `SYMBOL_TABLE` and double hyphens
# on (correct.py sets both). Space replaces a key typed from a word start.
SYMBOL_TABLE = ['>=\t\u2265', 'g.h\tGitHub', 'c/o\tcare of', '(c)\t\u00a9']
SYMBOL_SENTENCES = [
    ('>= ', '\u2265 '),
    ('a >= b ', 'a \u2265 b '),
    # Symbols before the key stay.
    ('(>= ', '(\u2265 '),
    ('g.h ', 'GitHub '),
    ('c/o ', 'care of '),
    ('(c) ', '\u00a9 '),
    # Not from a word start: as typed.
    ('x>= ', 'x>= '),
    # The caret moved between the keys: as typed.
    (['>=', 'LEFT', 'RIGHT', ' '], '>= '),
    # No such key: as typed.
    ('>=x ', '>=x '),
    # A key mistyped and taken off with Backspace, as on Linux.
    (['>x', 'BS', '= '], '\u2265 '),
    # Typed over a selection: the editor types `>` in its place.
    (['x', 'CTRL+a', '>= '], '\u2265 '),
    # Double hyphens still give a dash, and Space after them is a Space.
    ('a -- b ', 'a \u2014 b '),
]

ENTER_SENTENCES = [
    ('Vn ', 'Việt Nam '),
    (['Vn', '\n', 'a'], 'Việt Nam\na'),
    (['ko', '\n', 'a'], 'không\na'),
    # An English word comes back as at Space; a word Enter does not change
    # is left to the app.
    (['issue', '\n', 'a'], 'issue\na'),
    (['vieetj', '\n', 'a'], 'việt\na'),
    # One line break per Enter, expanded or not.
    (['Vn', '\n', 'Vn', '\n', 'a'], 'Việt Nam\nViệt Nam\na'),
    # Enter is not taken back: Backspace right after deletes the line break.
    (['Vn', '\n', 'BS', ' '], 'Việt Nam '),
]

# A tap of Ctrl keeps the word as shown and starts a new one. Case 0 is the
# control: Space brings an English word back here at all.
LOCK_SENTENCES = [
    ('issue ', 'issue '),
    (['issue', 'CTRL', ' '], 'isue '),
    (['d', 'CTRL', 'd', ' '], 'dd '),
    (['tieng', 'CTRL', 'as', ' '], 'tiengá '),
    # A letter typed and deleted after the tap leaves the lock in place.
    (['d', 'CTRL', 'x', 'BS', 'd', ' '], 'dd '),
    # Each further tap swaps the word between its keys and its marks. Only
    # where words are rewritten in place (Notepad, WPF): elsewhere the first
    # tap commits the word, as Linux's preedit does, and the others do nothing.
    (['tieengs', 'CTRL', 'CTRL', ' '], {'in_place': 'tieengs ', 'else': 'tiếng '}),
    (['tieengs', 'CTRL', 'CTRL', 'CTRL', ' '], 'tiếng '),
    # A word shown as its keys gets its marks at the first tap.
    (['tunx', 'CTRL', ' '], {'in_place': 'tũn ', 'else': 'tunx '}),
    (['tunx', 'CTRL', 'CTRL', ' '], 'tunx '),
    # Any other key ends the toggle, one that types nothing too.
    (['tieengs', 'CTRL', 'a', 'CTRL', ' '], 'tiếnga '),
    (['tieengs', 'CTRL', 'ESC', 'CTRL', ' '], 'tiếng '),
]

# The same kinds of sentence typed with VNI (InputMethod=VNI): digits compose.
VNI_SENTENCES = [
    ('Vie65t Nam ', 'Việt Nam '),
    ('To6i d9ang go4 tie61ng Vie65t ', 'Tôi đang gõ tiếng Việt '),
    ('nguo7i2 d9u7o7ng2 ', 'người đường '),
    ('Xin cha2o 123 ca1c ba5n. ', 'Xin chào 123 các bạn. '),
]

# Gõ ngắn: one key for a final (g, h, k) and an onset (z, f, j, q).
def in_consoles(there, elsewhere):
    """What a case gives in consoles, where the app takes each Backspace."""
    return {**dict.fromkeys(('terminal', 'alacritty', 'conhost', 'conhost11', 'cmdcon'), there), 'else': elsewhere}


SHORT_SENTENCES = [
    ('Tooi khoog bieets zuowcj ', 'Tôi không biết được '),
    ('fair saks jos qeen ah ', 'phải sách gió quên anh '),
    ('Xin khoong sachs dduowcj 123. ', 'Xin không sách được 123. '),
    ('zalo facebook windows ', 'zalo facebook windows '),
    # Backspace takes one letter of the word shown, and typing goes on.
    (['k', 'h', 'o', 'o', 'g', 'BS', 'g', ' '], 'không '),
    (['f', 'a', 'i', 'r', 'BS', 'i', ' '], 'phải '),
    (['k', 'h', 'o', 'o', 'g', 'BS', 'BS', 'i', ' '], 'khôi '),
    # Right after a stray key it brings the word back, except in a terminal.
    (['f', 'a', 'i', 'r', 'b', 'BS', ' '], in_consoles('fair ', 'phải ')),
    (['a', ' ', 'z', 'u', 'o', 'w', 'c', 'j', 'b', 'BS', 'BS', 'c', ' '], in_consoles('a zuowcc ', 'a được ')),
    # Typed in full, the word never lost its marks.
    (['p', 'h', 'a', 'i', 'r', 'b', 'BS', ' '], 'phải '),
]
SHORT_VNI_SENTENCES = [
    ('To6i kho6g bie6t1 zu7o7c5 ', 'Tôi không biết được '),
    ('fai3 sak1 jo1 ah ', 'phải sách gió anh '),
    (['k', 'h', 'o', '6', 'g', 'BS', 'g', ' '], 'không '),
    (['f', 'a', 'i', '3', '9', 'BS', ' '], in_consoles('fai3 ', 'phải ')),
    (['c', 'a', '1', 'b', 'BS', 'k', ' '], 'cách '),
]

# Words with two marks, typed in the orders people use (tone or mark last, w
# after the vowels). An app that reports its text late gets these wrong first.
WORDS = [
    ('nguoiwf ', 'người '), ('nguowif ', 'người '), ('nguwowif ', 'người '), ('nguoifw ', 'người '),
    ('duongwf ', 'dường '), ('dduowngf ', 'đường '), ('dduocwj ', 'được '),
    ('aas ', 'ấ '), ('asa ', 'ấ '), ('laauj ', 'lậu '), ('lauaj ', 'lậu '), ('ddaauf ', 'đầu '),
    ('ddauaf ', 'đầu '), ('tieengs ', 'tiếng '), ('tiengse ', 'tiếng '), ('vieejt ', 'việt '),
    ('vietje ', 'việt '), ('nuwowcs ', 'nước '), ('nuocws ', 'nước '), ('thuowngf ', 'thường '),
    ('thuongwf ', 'thường '), ('hoiwr ', 'hởi '), ('khoongr ', 'khổng '), ('khongor ', 'khổng '),
]

# Single keys for latency: (name, typed before, measured key, text after it
# under wingosen). Under a plain keyboard the text is just prefix + key.
KEYS = [
    ('plain', 'ba', 'n', 'ban'),
    ('tone', 'ban', 's', 'bán'),
    ('mark', 'vie', 'e', 'viê'),
    ('tone-long', 'nguwowi', 'f', 'người'),
    # Keys that end a word: they finish a composition where one is used.
    ('end', 'ban', ' ', 'ban '),
    # Đoán dấu gives the word its marks at the Space (GuessDiacritics=1).
    ('end-guess', 'toi di', ' ', 'toi đi '),
    # Sửa lỗi trượt phím fixes the word at the Space (the defaults).
    ('end-fix', 'xem phmi', ' ', 'xem phim '),
    # A chat abbreviation: the Space reads the shared counts file.
    ('end-shorthand', 'ko', ' ', 'không '),
    ('enter', 'ban', '\n', 'ban\n'),
    # Backspace alone, for the cost of the deletes a rewrite sends.
    ('back', 'bann', 'BS', 'ban'),
]
# Enter runs a command in a terminal: measured only when asked for.
DEFAULT_KEYS = [k[0] for k in KEYS if k[0] not in ('enter', 'back', 'end-shorthand', 'end-guess', 'end-fix')]

# Đoán dấu: keys, the text where it guesses (in place, compositions,
# Notepad++), and the text as typed. Expected text comes from the shipped
# table through the typing layer on Linux. The first word of a sentence gets
# no marks, as on Linux.
_GUESS = [
    ('toi di hoc ', 'toi đi học ', 'toi di hoc '),
    ('hom nay troi dep qua ', 'hom nay trời đẹp quá ', 'hom nay troi dep qua '),
    ('toi di hoc, ', 'toi đi học, ', 'toi di hoc, '),
    # Backspace right after brings back the word as typed; then typed on.
    (['toi di hoc ', 'BS'], 'toi đi hoc', 'toi di hoc'),
    (['toi di hoc ', 'BS', ' '], 'toi đi hoc ', 'toi di hoc '),
    (['toi di hoc,', 'BS'], 'toi đi hoc', 'toi di hoc'),
    # A mark typed on its own ends the sentence: "troi" starts a new one.
    ('hom nay . troi dep qua ', 'hom nay . troi đẹp quá ', 'hom nay . troi dep qua '),
    # Enter after a word end starts a new sentence, as a digit does.
    (['toi di hoc ', '\n', 'di hoc '], 'toi đi học \ndi học ', 'toi di hoc \ndi hoc '),
    ('hom nay 1 troi dep qua ', 'hom nay 1 troi đẹp quá ', 'hom nay 1 troi dep qua '),
    # A second Space keeps the sentence.
    ('hom nay  troi dep qua ', 'hom nay  trời đẹp quá ', 'hom nay  troi dep qua '),
    # A new sentence after the caret moved, with text before it.
    (['xin chao ', 'LEFT', 'RIGHT', 'hom nay troi dep qua '], 'xin chào hom nay trời đẹp quá ',
     'xin chao hom nay troi dep qua '),
    # A word that may be English stays as keys while guessing.
    ('is chaf ', 'is chà ', 'í chà '),
    # Backspace inside a word keeps the sentence.
    (['toi di hock', 'BS', ' '], 'toi đi học ', 'toi di hoc '),
    (['toi di hoc', '\n', 'a'], 'toi đi học\na', 'toi di hoc\na'),
    # Words typed with their marks and English words stay.
    ('tooi ddi hocj ', 'tôi đi học ', 'tôi đi học '),
    ('issue office ', 'issue office ', 'issue office '),
]
GUESS_SENTENCES = [(k, g) for k, g, _ in _GUESS]
# With GuessDiacritics=0 and FixTypos=0: as typed everywhere.
GUESS_OFF_SENTENCES = [(k, p) for k, _, p in _GUESS]

# Sửa lỗi trượt phím alone, the default: mistyped words are fixed, no marks are
# added. Expected text from the shipped table through the typing layer on
# Linux. Fixing is at its strongest, with wide fixing (Telex words two or
# three keys off), as on Linux since ngosen/ngosen#1421.
FIX_SENTENCES = [
    ('xem phmi ', 'xem phim '),
    ('di xem phmi ', 'di xem phim '),
    ('xem phmi, ', 'xem phim, '),
    ('toi dang lma viec ', 'toi dang lam viec '),
    ('tooi xem phmi ', 'tôi xem phim '),
    # Backspace right after brings back the word as typed.
    (['xem phmi ', 'BS'], 'xem phmi'),
    (['xem phmi ', 'BS', ' '], 'xem phmi '),
    # No marks are added: these change only with Đoán dấu on.
    ('toi di hoc ', 'toi di hoc '),
    ('hom nay troi dep qua ', 'hom nay troi dep qua '),
    # Fixed at the strongest level, not at the cautious one.
    ('xem lma ', 'xem lam '),
    # Wide fixing: two or three keys slipped.
    ('ngay rhyws ', 'ngay th\u1ee9 '),
    # Two words typed together are split, not read as a tone-key slip.
    ('bowvow ', 'b\u01a1 v\u01a1 '),
    ('cowmno ', 'c\u01a1m no '),
]
