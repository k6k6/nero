local t = require('test.testutil')
local describe, it, before_each = t.describe, t.it, t.before_each
local pcall_err = t.pcall_err
local n = require('test.functional.testnvim')()

local clear, feed = n.clear, n.feed
local eq, neq, eval = t.eq, t.neq, n.eval

describe('&encoding', function()
  before_each(function()
    clear()
    -- sanity check: tests should run with encoding=utf-8
    eq('utf-8', eval('&encoding'))
    eq(3, eval('strwidth("Bär")'))
  end)

  it('cannot be changed after setup', function()
    t.matches('E519%:', t.pcall_err(n.command, 'set encoding=latin1'))
    eq('utf-8', eval('&encoding'))
    -- check nvim is still in utf-8 mode
    eq(3, eval('strwidth("Bär")'))
  end)

  it('cannot be changed before startup', function()
    clear('--cmd', 'set enc=latin1')
    -- error message expected
    feed('<cr>')
    neq(nil, string.find(eval('v:errmsg'), '^E519:'))
    eq('utf-8', eval('&encoding'))
    eq(3, eval('strwidth("Bär")'))
  end)

  it('can be set to utf-8 without error', function()
    n.command('set encoding=utf-8')
    eq('', eval('v:errmsg'))

    clear('--cmd', 'set enc=utf-8')
    eq('', eval('v:errmsg'))
  end)
end)

describe("'fileencoding'", function()
  before_each(clear)

  it('keeps the original file when the requested encoding is unsupported', function()
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    eq(0, n.fn.writefile({ 'old', '' }, path, 'b'))
    n.command('edit ' .. n.fn.fnameescape(path))
    n.api.nvim_set_current_line('ABC')
    -- CP037 exists in Windows but not in Neovim's Windows converter.
    n.api.nvim_set_option_value('fileencoding', t.is_os('win') and 'cp037' or 'unknown-codec', {})
    t.matches('E213:', pcall_err(n.command, 'write'))
    eq({ 'old', '' }, n.fn.readfile(path, 'b'))
    eq(1, eval('&modified'))
    n.command('setlocal fileencoding=utf-8')
    n.command('write')
    eq({ 'ABC', '' }, n.fn.readfile(path, 'b'))
  end)

  it('preserves Romanian text when editing an ISO-8859-16 file', function()
    if
      not t.is_os('win') and n.exec_lua([[return vim.iconv('A', 'utf-8', 'iso-8859-16') == nil]])
    then
      t.skip(true, 'system iconv has no ISO-8859-16 codec')
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local bytes = '\170tiin\254\227 \186i \254ar\227 \164 \195\227 \206\238'
    eq(0, n.fn.writefile({ bytes, '' }, path, 'b'))
    n.command('edit ++enc=iso-8859-16 ' .. n.fn.fnameescape(path))
    eq({ 'iso-8859-16', 0 }, eval('[&l:fileencoding, &l:readonly]'))
    local text = 'Știință și țară € Ăă Îî'
    eq(text, n.api.nvim_get_current_line())
    n.api.nvim_set_current_line(text .. '!')
    n.command('write')
    eq({ bytes .. '!', '' }, n.fn.readfile(path, 'b'))
    n.command('edit! ++enc=iso-8859-16')
    eq(text .. '!', n.api.nvim_get_current_line())
  end)

  it('edits HKSCS tones and characters added in successive editions on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    for _, case in ipairs({
      { '1999', '', '' },
      { '2001', '\140\064', '倻' },
      { '2004', '\135\064', '䏰' },
      { '2008', '\135\122', '㡵' },
    }) do
      eq(0, n.fn.writefile({ case[2] .. '\136\098', '' }, path, 'b'))
      n.command('edit! ++enc=big5-hkscs:' .. case[1] .. ' ' .. n.fn.fnameescape(path))
      eq(case[3] .. 'Ê̄', n.api.nvim_get_current_line())
      n.api.nvim_set_current_line(case[3] .. 'ê̌!')
      n.command('write')
      eq({ case[2] .. '\136\165!', '' }, n.fn.readfile(path, 'b'))
    end
  end)

  it('preserves locking and single shifts when editing ISO-2022-CN files on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local gb, plane2 = '\027$)A\014VP', '\027$*H\027N!!'
    for _, case in ipairs({
      { 'iso-2022-cn', '', '' },
      { 'iso-2022-cn-ext', '\027$+J\027O$l\027$)E+!', '𦍋ᾱ' },
    }) do
      local bytes = gb .. plane2 .. case[2] .. '\015'
      eq(0, n.fn.writefile({ bytes, '' }, path, 'b'))
      n.command('edit! ++enc=' .. case[1] .. ' ' .. n.fn.fnameescape(path))
      eq('中乂' .. case[3], n.api.nvim_get_current_line())
      n.api.nvim_set_current_line('中乂' .. case[3] .. '!')
      n.command('write')
      eq({ bytes .. '!', '' }, n.fn.readfile(path, 'b'))
    end
  end)

  it('edits EUC-TW plane 1 and supplementary text on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local plane15 = '\142\175\161\161'
    eq(0, n.fn.writefile({ '\194\194' .. plane15, '' }, path, 'b'))
    n.command('edit ++enc=euc-tw ' .. n.fn.fnameescape(path))
    eq('€𠀂', n.api.nvim_get_current_line())
    n.api.nvim_set_current_line('𠀂 €')
    n.command('write')
    eq({ plane15 .. ' \194\194', '' }, n.fn.readfile(path, 'b'))
  end)

  it('designates Korean text on each written ISO-2022-KR line on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local kr = '\027$)C\014GQ\015'
    eq(0, n.fn.writefile({ 'A' .. kr, kr, '' }, path, 'b'))
    n.command('edit ++enc=iso-2022-kr ' .. n.fn.fnameescape(path))
    eq({ 'A한', '한' }, n.api.nvim_buf_get_lines(0, 0, -1, false))
    n.api.nvim_set_current_line('한A한')
    n.command('write')
    eq({ kr .. 'A\014GQ\015', kr, '' }, n.fn.readfile(path, 'b'))
  end)

  it('edits escaped C99 and Java text without decoding non-hex digits on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    for _, case in ipairs({ { 'c99', '\\U0001f642' }, { 'java', '\\ud83d\\ude42' } }) do
      local bytes = '\\u00e0 ' .. case[2] .. ' \\u00dG'
      eq(0, n.fn.writefile({ bytes, '' }, path, 'b'))
      n.command('edit! ++enc=' .. case[1] .. ' ' .. n.fn.fnameescape(path))
      eq('à 🙂 \\u00dG', n.api.nvim_get_current_line())
      n.api.nvim_set_current_line('à 🙂 \\u00dG!')
      n.command('write')
      eq({ bytes .. '!', '' }, n.fn.readfile(path, 'b'))
    end
  end)

  it('preserves literal tildes on writing and reopening HZ on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local bytes = 'USD ~~100 ~{VP~}'
    eq(0, n.fn.writefile({ bytes, '' }, path, 'b'))
    n.command('edit ++enc=hz ' .. n.fn.fnameescape(path))
    eq('USD ~100 中', n.api.nvim_get_current_line())
    n.api.nvim_set_current_line('USD ~200 中~中')
    n.command('write')
    eq({ 'USD ~~200 ~{VP~}~~~{VP~}', '' }, n.fn.readfile(path, 'b'))
    n.command('edit! ++enc=hz')
    eq({ 'USD ~200 中~中', 0 }, eval('[getline(1), &l:readonly]'))
  end)

  it('preserves Macintosh, Lao, and CP853 bytes through an edit on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    for _, case in ipairs({
      { 'machebrew', 0xc7, 'וֹ' },
      { 'macarabic', 0xc7, 'ا' },
      { 'macthai', 0xa1, 'ก' },
      { 'mulelao-1', 0xfc, 'ໜ' },
      { 'cp853', 0x86, 'ĉ' },
    }) do
      local enc, byte, text = case[1], string.char(case[2]), case[3]
      eq(0, n.fn.writefile({ byte, '' }, path, 'b'))
      n.command('edit! ++enc=' .. enc .. ' ' .. n.fn.fnameescape(path))
      eq({ enc, 0, text }, eval('[&l:fileencoding, &l:readonly, getline(1)]'))
      n.api.nvim_set_current_line(text .. '!')
      n.command('write')
      eq({ byte .. '!', '' }, n.fn.readfile(path, 'b'))
    end
  end)

  it('writes the canonical Windows ARMSCII-8 punctuation bytes', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local price, dram = '\182\199\221', '\185\241\179\217'
    eq(0, n.fn.writefile({ price .. ' (' .. dram .. ').', '' }, path, 'b'))
    n.command('edit ++enc=armscii-8 ' .. n.fn.fnameescape(path))
    local text = 'Գին (դրամ).'
    eq(text, n.api.nvim_get_current_line())
    n.api.nvim_set_current_line(text .. '!')
    n.command('write')
    eq({ price .. ' \165' .. dram .. '\164\169!', '' }, n.fn.readfile(path, 'b'))
    n.command('edit! ++enc=armscii-8')
    eq(text .. '!', n.api.nvim_get_current_line())
  end)

  it('edits yen prices in the Japanese and Chinese ISO 646 variants on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    for _, case in ipairs({ { 'iso646-jp', '\\' }, { 'iso646-cn', '$' } }) do
      eq(0, n.fn.writefile({ case[2] .. '500', '' }, path, 'b'))
      n.command('edit! ++enc=' .. case[1] .. ' ' .. n.fn.fnameescape(path))
      eq('¥500', n.api.nvim_get_current_line())
      n.api.nvim_set_current_line('¥600')
      n.command('write')
      eq({ case[2] .. '600', '' }, n.fn.readfile(path, 'b'))
    end
  end)

  it('distinguishes Shift-JIS yen prices from CP932 backslashes on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local bytes = '\137\191\138\105: \\100 ~ \182'
    for _, case in ipairs({
      { 'sjis', '価格: ¥100 ‾ ｶ' },
      { 'cp932', '価格: \\100 ~ ｶ' },
    }) do
      eq(0, n.fn.writefile({ bytes, '' }, path, 'b'))
      n.command('edit! ++enc=' .. case[1] .. ' ' .. n.fn.fnameescape(path))
      eq(case[2], n.api.nvim_get_current_line())
      n.api.nvim_set_current_line(case[2] .. '!')
      n.command('write')
      eq({ bytes .. '!', '' }, n.fn.readfile(path, 'b'))
    end
  end)

  it('protects EUC-KR files containing CP949-only characters on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local price = '\176\161\176\221: '
    for _, case in ipairs({
      { '\129\065', '갂', '?A' },
      { '\201\161', n.fn.nr2char(0xe000), '??' },
    }) do
      local bytes = price .. case[1]
      eq(0, n.fn.writefile({ bytes, '' }, path, 'b'))
      n.command('edit! ++enc=euc-kr ' .. n.fn.fnameescape(path))
      eq({ 'euc-kr', 1 }, eval('[&l:fileencoding, &l:readonly]'))
      eq('가격: ' .. case[3], n.api.nvim_get_current_line())
      n.api.nvim_set_current_line('changed')
      t.matches('E45:', pcall_err(n.command, 'write'))
      eq({ bytes, '' }, n.fn.readfile(path, 'b'))

      n.command('edit! ++enc=cp949')
      eq({ 'cp949', 0 }, eval('[&l:fileencoding, &l:readonly]'))
      eq('가격: ' .. case[2], n.api.nvim_get_current_line())
      n.api.nvim_set_current_line('가격: ' .. case[2] .. '!')
      n.command('write')
      eq({ bytes .. '!', '' }, n.fn.readfile(path, 'b'))
    end
  end)

  it('edits a Korean price in both spellings of Johab on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local price = '\136\097\137\098: \\'
    for _, name in ipairs({ 'johab', 'cp1361' }) do
      eq(0, n.fn.writefile({ price .. '500', '' }, path, 'b'))
      n.command('edit! ++enc=' .. name .. ' ' .. n.fn.fnameescape(path))
      eq({ name, 0, '가격: ₩500' }, eval('[&l:fileencoding, &l:readonly, getline(1)]'))
      n.api.nvim_set_current_line('가격: ₩600')
      n.command('write')
      eq({ price .. '600', '' }, n.fn.readfile(path, 'b'))
    end
  end)

  it('reads GB2312 punctuation without accepting a CP936-only file on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local price = '\188\219\184\241: '
    local punctuation = price .. '\161\164\161\170'
    eq(0, n.fn.writefile({ punctuation, '' }, path, 'b'))
    for _, case in ipairs({ { 'gb2312', '价格: ・―' }, { 'cp936', '价格: ·—' } }) do
      n.command('edit! ++enc=' .. case[1] .. ' ' .. n.fn.fnameescape(path))
      eq(case[2], n.api.nvim_get_current_line())
      n.api.nvim_set_current_line(case[2] .. '!')
      n.command('write')
      eq({ punctuation .. '!', '' }, n.fn.readfile(path, 'b'))
      eq(0, n.fn.writefile({ punctuation, '' }, path, 'b'))
    end
    local extension = price .. '\129\064'
    eq(0, n.fn.writefile({ extension, '' }, path, 'b'))
    n.command('edit! ++enc=gb2312')
    eq({ 'euc-cn', 1 }, eval('[&l:fileencoding, &l:readonly]'))
    eq('价格: ?@', n.api.nvim_get_current_line())
    n.api.nvim_set_current_line('changed')
    t.matches('E45:', pcall_err(n.command, 'write'))
    eq({ extension, '' }, n.fn.readfile(path, 'b'))
  end)

  it('edits the pairs that Big5 and CP950 define differently on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local price = '\187\249\174\230: '
    local punctuation = price .. '\161\069\161\194'
    for _, case in ipairs({ { 'big5', '價格: •‾' }, { 'cp950', '價格: ‧¯' } }) do
      eq(0, n.fn.writefile({ punctuation, '' }, path, 'b'))
      n.command('edit! ++enc=' .. case[1] .. ' ' .. n.fn.fnameescape(path))
      eq({ case[1], 0, case[2] }, eval('[&l:fileencoding, &l:readonly, getline(1)]'))
      n.api.nvim_set_current_line(case[2] .. '!')
      n.command('write')
      eq({ punctuation .. '!', '' }, n.fn.readfile(path, 'b'))
    end
    local euro = price .. '\163\225'
    eq(0, n.fn.writefile({ euro, '' }, path, 'b'))
    n.command('edit! ++enc=big5')
    eq({ 'big5', 1, '價格: ??' }, eval('[&l:fileencoding, &l:readonly, getline(1)]'))
    n.api.nvim_set_current_line('changed')
    t.matches('E45:', pcall_err(n.command, 'write'))
    eq({ euro, '' }, n.fn.readfile(path, 'b'))
    n.command('edit! ++enc=cp950')
    eq({ 'cp950', 0, '價格: €' }, eval('[&l:fileencoding, &l:readonly, getline(1)]'))
    n.api.nvim_set_current_line('價格: €!')
    n.command('write')
    eq({ euro .. '!', '' }, n.fn.readfile(path, 'b'))
  end)

  it('reads and writes GB18030 as each edition defines it on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    -- ¥ and 😀, then a pair and a sequence that GB 18030-2022 gives to
    -- private-use characters.
    local text = '\129\048\132\054\148\057\252\054\254\081\130\053\144\055'
    local private = '\238\160\150\238\160\158'
    for _, case in ipairs({
      -- The 2005 edition writes the characters it reads there elsewhere.
      { 'gb18030', '¥😀𠂇龴', '\129\048\132\054\148\057\252\054\149\050\144\049\254\089' },
      { 'gb18030:2022', '¥😀' .. private, text },
    }) do
      eq(0, n.fn.writefile({ text, '' }, path, 'b'))
      n.command('edit! ++enc=' .. case[1] .. ' ' .. n.fn.fnameescape(path))
      eq({ case[1], 0, case[2] }, eval('[&l:fileencoding, &l:readonly, getline(1)]'))
      n.command('write')
      eq({ case[3], '' }, n.fn.readfile(path, 'b'))
    end
    -- No character has the first sequence.
    eq(0, n.fn.writefile({ '\132\049\165\048', '' }, path, 'b'))
    n.command('edit! ++enc=gb18030')
    eq({ 'gb18030', 1, '?1?0' }, eval('[&l:fileencoding, &l:readonly, getline(1)]'))
  end)

  it('reads and writes the Unicode forms that libiconv names on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    for _, case in ipairs({
      -- Byte order marks switch the order anywhere; writing uses big-endian
      -- without one.
      { 'csunicode', '\255\254A\0\254\255\0B\0\n', '\0A\0B\0\n' },
      { 'unicodelittle', 'A\0B\0\n\0', 'A\0B\0\n\0' },
      { 'ucs-2-internal', 'A\0B\0\n\0', 'A\0B\0\n\0' },
      { 'csucs4', '\255\254\0\0A\0\0\0\0\0\254\255\0\0\0B\0\0\0\n', '\0\0\0A\0\0\0B\0\0\0\n' },
    }) do
      local file = assert(io.open(path, 'wb'))
      file:write(case[2])
      file:close()
      n.command('edit! ++enc=' .. case[1] .. ' ' .. n.fn.fnameescape(path))
      eq({ case[1], 0, 'AB' }, eval('[&l:fileencoding, &l:readonly, getline(1)]'))
      n.command('write')
      file = assert(io.open(path, 'rb'))
      eq(case[3], file:read('*a'))
      file:close()
    end
  end)

  it('composes pointed Hebrew letters in a CP1255 file on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    -- Shin, shin dot, qamats, lamed, vav, holam, final mem.
    local bytes = '\249\209\200\236\229\201\237'
    eq(0, n.fn.writefile({ bytes, '' }, path, 'b'))
    n.command('edit ++enc=cp1255 ' .. n.fn.fnameescape(path))
    eq({ 'cp1255', 0 }, eval('[&l:fileencoding, &l:readonly]'))
    local text = n.fn.list2str({ 0xfb2a, 0x5b8, 0x5dc, 0xfb4b, 0x5dd })
    eq(text, n.api.nvim_get_current_line())
    n.api.nvim_set_current_line(text .. '!')
    n.command('write')
    eq({ bytes .. '!', '' }, n.fn.readfile(path, 'b'))
  end)

  it('composes Vietnamese tone marks in CP1258 and TCVN files on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    local text = 'Tiếng Việt Ṍ'
    for _, case in ipairs({
      { 'cp1258', 'Ti\234\236ng Vi\234\242t \211\222' },
      { 'tcvn', 'Ti\213ng Vi\214t \149\178' },
    }) do
      eq(0, n.fn.writefile({ case[2], '' }, path, 'b'))
      n.command('edit! ++enc=' .. case[1] .. ' ' .. n.fn.fnameescape(path))
      eq({ case[1], 0 }, eval('[&l:fileencoding, &l:readonly]'))
      eq(text, n.api.nvim_get_current_line())
      n.api.nvim_set_current_line(text .. '!')
      n.command('write')
      eq({ case[2] .. '!', '' }, n.fn.readfile(path, 'b'))
    end
  end)

  it('edits EUC-JP text from all three JIS character sets on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    -- JIS X 0208 kanji, a JIS X 0212 kanji and a half-width katakana.
    local bytes = '\178\193\179\202: \143\176\161 \142\182 ~'
    eq(0, n.fn.writefile({ bytes, '' }, path, 'b'))
    n.command('edit ++enc=euc-jp ' .. n.fn.fnameescape(path))
    eq({ 'euc-jp', 0 }, eval('[&l:fileencoding, &l:readonly]'))
    eq('価格: 丂 ｶ ~', n.api.nvim_get_current_line())
    n.api.nvim_set_current_line('価格: 丂 ｶ ~ ¥100 ‾ ～')
    n.command('write')
    eq({ bytes .. ' \\100 ~ \143\162\183', '' }, n.fn.readfile(path, 'b'))
    eq({ '亜', '丂' }, eval([=[[iconv('0!', 'x0208', 'utf-8'), iconv('0!', 'x0212', 'utf-8')]]=]))

    local symbol = '\178\193\179\202: \173\161'
    eq(0, n.fn.writefile({ symbol, '' }, path, 'b'))
    n.command('edit! ++enc=euc-jp')
    eq({ 'euc-jp', 1 }, eval('[&l:fileencoding, &l:readonly]'))
    eq('価格: ??', n.api.nvim_get_current_line())
    n.api.nvim_set_current_line('changed')
    t.matches('E45:', pcall_err(n.command, 'write'))
    eq({ symbol, '' }, n.fn.readfile(path, 'b'))
  end)

  it('edits ISO-2022-JP text across its character sets on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    -- JIS X 0208 kanji, ASCII, and the JIS X 0201 Roman yen sign.
    local bytes = '\27$B2A3J\27(B: \27(J\\\27(B100'
    eq(0, n.fn.writefile({ bytes, '' }, path, 'b'))
    n.command('edit ++enc=iso-2022-jp ' .. n.fn.fnameescape(path))
    eq({ 'iso-2022-jp', 0 }, eval('[&l:fileencoding, &l:readonly]'))
    eq('価格: ¥100', n.api.nvim_get_current_line())
    n.command('write')
    eq({ bytes, '' }, n.fn.readfile(path, 'b'))
    eq('\27$B0!\27(B', n.fn.iconv('亜', 'utf-8', 'iso-2022-jp'))
    eq('??', n.fn.iconv('丂', 'utf-8', 'iso-2022-jp'))
    eq('\27$(D0!\27(B', n.fn.iconv('丂', 'utf-8', 'iso-2022-jp-1'))
    eq('丂', n.fn.iconv('\27$(D0!\27(B', 'iso-2022-jp-1', 'utf-8'))
  end)

  it('edits ISO-2022-JP-2 text across its character sets on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    -- JIS X 0208, KS C 5601, GB 2312 and JIS X 0201 katakana, and single
    -- shifts into ISO-8859-7 and ISO-8859-1, which a new line designates again.
    local bytes = {
      '\27$B2A3J\27(B \27.F\27N$5 \27.A\27N=',
      '\27$(CGQ19>n\27(B \27.A\27N+\27$AUb\27$BP$\27N;\27(B \27(I6E\27(B \27.F\27N$',
      '',
    }
    eq(0, n.fn.writefile(bytes, path, 'b'))
    n.command('edit ++enc=iso-2022-jp-2 ' .. n.fn.fnameescape(path))
    eq({ 'iso-2022-jp-2', 0 }, eval('[&l:fileencoding, &l:readonly]'))
    local text = { '価格 €5 ½', '한국어 «这个» ｶﾅ €' }
    eq(text, n.api.nvim_buf_get_lines(0, 0, -1, true))
    n.command('write')
    eq(bytes, n.fn.readfile(path, 'b'))
    -- The language tag "ko" prefers KS C 5601 to JIS X 0208.
    local korean = '\243\160\128\129\243\160\129\171\243\160\129\175一'
    eq('\27$(Cli\27(B', n.fn.iconv(korean, 'utf-8', 'iso-2022-jp-2'))
    eq('\27$(Cli\27(B', n.fn.iconv(korean, 'utf-8', 'csiso2022jp2'))
  end)

  it('edits CP50221 text with its Windows extensions on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    -- JIS X 0208 with NEC row 13, JIS X 0212 with IBM's extensions, and
    -- JIS X 0201 katakana.
    local bytes = '\27$B2A3J-!\27(B \27$(Ds!tc\27(B \27(I6E\27(B'
    eq(0, n.fn.writefile({ bytes, '' }, path, 'b'))
    n.command('edit ++enc=cp50221 ' .. n.fn.fnameescape(path))
    eq({ 'cp50221', 0 }, eval('[&l:fileencoding, &l:readonly]'))
    eq('価格① ⅰ靍 ｶﾅ', n.api.nvim_get_current_line())
    n.command('write')
    eq({ bytes, '' }, n.fn.readfile(path, 'b'))
    -- CP50222 writes katakana as JIS X 0201 Roman shifted out.
    eq('ｶﾅ¥', n.fn.iconv('\27(J\0146E\015\\\27(B', 'iso-2022-jp-ms', 'utf-8'))
  end)

  it('edits UTF-7 text on Windows', function()
    if t.skip(not t.is_os('win'), 'other platforms use their system iconv mappings') then
      return
    end
    local path = t.tmpname()
    t.finally(function()
      os.remove(path)
    end)
    -- Base64 runs that "-" and other characters end, a surrogate pair, and
    -- "+-" for "+".
    eq(0, n.fn.writefile({ 'Hi Mom -+Jjo--!', '+AKM-1 +IKw. +2D3eAA 1+-1', '' }, path, 'b'))
    n.command('edit ++enc=utf-7 ' .. n.fn.fnameescape(path))
    eq({ 'utf-7', 0 }, eval('[&l:fileencoding, &l:readonly]'))
    eq({ 'Hi Mom -☺-!', '£1 €. 😀 1+1' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    n.command('write')
    -- libiconv writes optional direct characters, such as "!", in base64.
    eq({ 'Hi Mom -+Jjo--+ACE', '+AKM-1 +IKw. +2D3eAA 1+-1', '' }, n.fn.readfile(path, 'b'))
  end)

  it('keeps the 8bit-/2byte- prefix unless the name is known', function()
    local expected = {
      ['8bit-latin1'] = 'latin1',
      ['8BIT_Latin_1'] = 'latin1',
      ['8bit-ansi'] = 'latin1',
      ['8bit-cp437'] = 'cp437',
      ['2byte-cp932'] = 'cp932',
      ['8bit-cp1252'] = '8bit-cp1252',
      ['8bit-microsoft-cp1252'] = '8bit-cp1252',
      ['8bit-iso8859-16'] = '8bit-iso-8859-16',
      ['2byte-big5hkscs'] = '2byte-big5hkscs',
      ['8BIT_Foo'] = '8bit-foo',
    }
    local actual = {}
    for name in pairs(expected) do
      n.command('setlocal fileencoding=' .. name)
      actual[name] = eval('&fileencoding')
    end
    eq(expected, actual)
  end)
end)
