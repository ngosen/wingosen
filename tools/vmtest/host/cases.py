"""What the kit types. Telex in, expected text out."""

# Whole sentences for correctness. A list mixes text with named keys (vm.K).
SENTENCES = [
    (['vieetj', 'BS', 't', ' '], 'việt '),
    # Tone added after leaving the word and coming back with Backspace.
    (['vieet ', 'BS', 'j', ' '], 'việt '),
    ('Tooi ddang gox tieengs Vieetj treen mays tinhs cuar minhf ', 'Tôi đang gõ tiếng Việt trên máy tính của mình '),
    ('nguwowif nhuwngx dduwowngf truwowngf thuowngf ', 'người những đường trường thường '),
    ('Xin chaof 123 cacs banj. ', 'Xin chào 123 các bạn. '),
    ('hoaf binhf, khoong sao ', 'hòa bình, không sao '),
]

# Words with two marks, typed in the orders people use (tone or mark last, w
# after the vowels). An app that reports its text late gets these wrong first.
WORDS = [
    ('nguoiwf ', 'người '), ('nguowif ', 'người '), ('nguwowif ', 'người '), ('nguoifw ', 'người '),
    ('duongwf ', 'dường '), ('dduowngf ', 'đường '), ('dduocwj ', 'được '),
    ('aas ', 'ấ '), ('asa ', 'ấ '), ('laaus ', 'lấu '), ('lauas ', 'lấu '), ('ddaauf ', 'đầu '),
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
    ('enter', 'ban', '\n', 'ban\n'),
    # Backspace alone, for the cost of the deletes a rewrite sends.
    ('back', 'bann', 'BS', 'ban'),
]
# Enter runs a command in a terminal: measured only when asked for.
DEFAULT_KEYS = [k[0] for k in KEYS if k[0] not in ('enter', 'back')]
