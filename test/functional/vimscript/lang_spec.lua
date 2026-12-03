local t = require('test.testutil')
local n = require('test.functional.testnvim')()

local describe, it, before_each, pending, finally =
  t.describe, t.it, t.before_each, t.pending, t.finally
local clear, eval, eq = n.clear, n.eval, t.eq
local command = n.command
local source = n.source

describe('vimscript', function()
  before_each(clear)

  if t.is_os('win') then
    it('uses the Windows user locale as a canonical fallback', function()
      clear({
        env = {
          LANG = '',
          LC_ALL = '',
          LC_CTYPE = '',
          LC_MESSAGES = '',
          LC_MONETARY = '',
          LC_TIME = '',
          LC_COLLATE = '',
        },
      })
      local lang = eval('v:lang')
      eq(true, lang:match('^[a-z][a-z]_') ~= nil)
      eq(lang, eval('v:ctype'))
      eq(lang, eval('v:lc_time'))
      eq(lang, eval('v:collate'))
      eq(lang:sub(1, 2), eval('&helplang'))
    end)

    it('initializes Windows locale categories from the environment', function()
      clear({
        env = {
          LANG = 'de_DE.UTF-8',
          LC_ALL = '',
          LC_CTYPE = '',
          LC_MESSAGES = '',
          LC_MONETARY = '',
          LC_TIME = '',
          LC_COLLATE = '',
        },
      })
      eq('de_DE.UTF-8', eval('v:lang'))
      eq('de_DE.UTF-8', eval('v:ctype'))
      eq('de_DE.UTF-8', eval('v:lc_time'))
      eq('de_DE.UTF-8', eval('v:collate'))
      eq('de', eval('&helplang'))
      eq('Juli', eval([[strftime('%B', 1594814400)]]))
    end)

    it('honors LC_ALL and per-category Windows locale overrides', function()
      clear({
        env = {
          LANG = 'de_DE.UTF-8',
          LC_ALL = 'C',
          LC_CTYPE = '',
          LC_MESSAGES = '',
          LC_MONETARY = '',
          LC_TIME = '',
          LC_COLLATE = '',
        },
      })
      eq('C', eval('v:lang'))
      eq('C', eval('v:ctype'))
      eq('C', eval('v:lc_time'))
      eq('C', eval('v:collate'))
      eq('', eval('&helplang'))
      eq({ 'A', 'B', 'b', 'e', 'ä' }, eval([[sort(['b', 'ä', 'e', 'A', 'B'], 'l')]]))

      clear({
        env = {
          LANG = 'en_US',
          LC_ALL = '',
          LC_CTYPE = '',
          LC_MESSAGES = '',
          LC_MONETARY = '',
          LC_TIME = 'de_DE.UTF-8',
          LC_COLLATE = 'C',
        },
      })
      eq('en_US', eval('v:lang'))
      eq('en_US', eval('v:ctype'))
      eq('de_DE.UTF-8', eval('v:lc_time'))
      eq('C', eval('v:collate'))
      eq('Juli', eval([[strftime('%B', 1594814400)]]))
      eq({ 'A', 'B', 'b', 'e', 'ä' }, eval([[sort(['b', 'ä', 'e', 'A', 'B'], 'l')]]))
    end)

    it('falls back to the C locale when LANG is invalid', function()
      clear({
        env = {
          LANG = 'bogus_XX',
          LC_ALL = '',
          LC_CTYPE = '',
          LC_MESSAGES = '',
          LC_MONETARY = '',
          LC_TIME = '',
          LC_COLLATE = '',
        },
      })
      eq('C', eval('v:lang'))
      eq('C', eval('v:ctype'))
      eq('C', eval('v:lc_time'))
      eq('C', eval('v:collate'))
      eq('', eval('&helplang'))
    end)

    it('keeps LC_MESSAGES unvalidated', function()
      clear({
        env = {
          LANG = 'en_US',
          LC_ALL = '',
          LC_CTYPE = '',
          LC_MESSAGES = 'bogus_XX',
          LC_MONETARY = '',
          LC_TIME = '',
          LC_COLLATE = '',
        },
      })
      eq('bogus_XX', eval('v:lang'))
      eq('bo', eval('&helplang'))
    end)

    it('updates v:lang after :language changes the locale', function()
      clear({
        env = {
          LANG = '',
          LC_ALL = '',
          LC_CTYPE = '',
          LC_MESSAGES = '',
          LC_MONETARY = '',
          LC_TIME = '',
          LC_COLLATE = '',
        },
      })
      n.command('language de_DE')
      eq('de_DE', eval('v:lang'))
      eq('de_DE', eval('v:ctype'))
      eq('Juli', eval([[strftime('%B', 1594814400)]]))
    end)
  end

  it('updates locale variables after :language C', function()
    n.command('language C')
    eq('C', eval('v:lang'))
    eq('C', eval('v:ctype'))
    eq('C', eval('v:lc_time'))
    eq('C', eval('v:collate'))
  end)

  it('parses `<SID>` with turkish locale', function()
    if not pcall(n.command, 'lang ctype tr_TR.UTF-8') then
      pending('Locale tr_TR.UTF-8 not supported')
      return
    end
    source([[
      let s:foo = 1
      func! <sid>_dummy_function()
        echo 1
      endfunc
      au VimEnter * call <sid>_dummy_function()
    ]])
    eq(nil, string.find(eval('v:errmsg'), '^E129'))
  end)

  it('str2float is not affected by locale', function()
    if not pcall(n.command, 'lang ctype sv_SE.UTF-8') then
      pending('Locale sv_SE.UTF-8 not supported')
      return
    end
    clear { env = { LANG = '', LC_NUMERIC = 'sv_SE.UTF-8' } }
    eq(2.2, eval('str2float("2.2")'))
  end)
end)

describe('message translations', function()
  local share_dir = t.paths.test_build_dir .. '/share'
  local locale_root = share_dir .. '/locale'
  local catalogs = {
    de = {
      ['Nero test message'] = 'Nero-Testnachricht',
      ['Nero message only in German'] = 'Nur auf Deutsch',
    },
    fr = { ['Nero test message'] = 'Message de test Nero' },
  }
  -- A locale that exists on the test machine; LOCPATH may supply it on Linux.
  local installed_locale = t.is_os('win') and 'en_US' or 'en_US.UTF-8'

  local function u32(value)
    local bytes = {}
    for i = 1, 4 do
      bytes[i] = value % 256
      value = math.floor(value / 256)
    end
    return string.char(unpack(bytes))
  end

  --- Encodes `messages` as a little-endian GNU MO catalog.
  local function mo_catalog(messages)
    local entries = { { '', 'Content-Type: text/plain; charset=UTF-8\n' } }
    for msgid, msgstr in pairs(messages) do
      entries[#entries + 1] = { msgid, msgstr }
    end
    table.sort(entries, function(a, b)
      return a[1] < b[1]
    end)
    local count = #entries
    local offset = 28 + 16 * count
    local descriptors, strings = {}, {}
    for column = 1, 2 do
      for _, entry in ipairs(entries) do
        local s = entry[column]
        descriptors[#descriptors + 1] = u32(#s) .. u32(offset)
        strings[#strings + 1] = s .. '\0'
        offset = offset + #s + 1
      end
    end
    return u32(0x950412de)
      .. u32(0)
      .. u32(count)
      .. u32(28)
      .. u32(28 + 8 * count)
      .. u32(0)
      .. u32(28 + 16 * count)
      .. table.concat(descriptors)
      .. table.concat(strings)
  end

  --- Installs `catalogs` beside the test binary until the test ends.
  local function install_catalogs()
    for lang in pairs(catalogs) do
      assert(not t.isdir(locale_root .. '/' .. lang), locale_root .. '/' .. lang .. ' exists')
    end
    local created = {}
    finally(function()
      for lang in pairs(catalogs) do
        n.rmdir(locale_root .. '/' .. lang)
      end
      for i = #created, 1, -1 do
        vim.uv.fs_rmdir(created[i])
      end
    end)
    for _, dir in ipairs({ share_dir, locale_root }) do
      if not t.isdir(dir) then
        assert(t.mkdir(dir))
        created[#created + 1] = dir
      end
    end
    for lang, messages in pairs(catalogs) do
      local dir = locale_root .. '/' .. lang .. '/LC_MESSAGES'
      assert(t.mkdir(vim.fs.dirname(dir)))
      assert(t.mkdir(dir))
      local file = assert(io.open(dir .. '/nvim.mo', 'wb'))
      file:write(mo_catalog(messages))
      file:close()
    end
  end

  --- Starts Nvim with only the given locale variables set.
  local function start(env)
    clear({ env = vim.tbl_extend('force', { LOCPATH = os.getenv('LOCPATH') }, env) })
  end

  local function translate(msgid)
    return eval(('gettext("%s")'):format(msgid))
  end

  local function start_installed(env)
    start(vim.tbl_extend('force', { LANG = installed_locale }, env))
    if eval('v:lang') ~= installed_locale then
      pending(('Locale %s not supported'):format(installed_locale))
      return false
    end
    return true
  end

  --- Checks that the installed catalogs translate, so untranslated results are meaningful.
  local function check_translations()
    if not start_installed({ LANGUAGE = 'de' }) then
      return false
    end
    eq('Nero-Testnachricht', translate('Nero test message'))
    return true
  end

  it('translates with each language in LANGUAGE', function()
    install_catalogs()
    if not check_translations() then
      return
    end

    start_installed({ LANGUAGE = 'fr:de' })
    eq('Message de test Nero', translate('Nero test message'))
    eq('Nur auf Deutsch', translate('Nero message only in German'))

    start_installed({ LANGUAGE = 'xx:de' })
    eq('Nero-Testnachricht', translate('Nero test message'))
  end)

  it('follows changes to LANGUAGE', function()
    install_catalogs()
    if not check_translations() then
      return
    end
    command("let $LANGUAGE = 'fr'")
    eq('Message de test Nero', translate('Nero test message'))
    command("let $LANGUAGE = 'fr:de'")
    eq('Nur auf Deutsch', translate('Nero message only in German'))
    command("let $LANGUAGE = ''")
    eq('Nero test message', translate('Nero test message'))

    start({ LANG = 'C' })
    eq('Nero test message', translate('Nero test message'))
    command("let $LANGUAGE = 'de'")
    eq('Nero test message', translate('Nero test message'))
  end)

  it('follows changes to the locale variables', function()
    install_catalogs()
    if not check_translations() then
      return
    end
    start({ LANG = 'C', LANGUAGE = 'de' })
    eq('Nero test message', translate('Nero test message'))
    command(("let $LANG = '%s'"):format(installed_locale))
    eq('Nero-Testnachricht', translate('Nero test message'))
    command("let $LC_ALL = 'C'")
    eq('Nero test message', translate('Nero test message'))
    command("let $LC_ALL = ''")
    eq('Nero-Testnachricht', translate('Nero test message'))
    command("let $LC_MESSAGES = 'nero_LOCALE_THAT_DOES_NOT_EXIST'")
    eq('Nero test message', translate('Nero test message'))
    command(('language messages %s'):format(installed_locale))
    eq('Nero-Testnachricht', translate('Nero test message'))
    command('language time C')
    eq('Nero-Testnachricht', translate('Nero test message'))

    start({
      LC_MESSAGES = 'nero_LOCALE_THAT_DOES_NOT_EXIST',
      LANG = installed_locale,
      LANGUAGE = 'de',
    })
    eq('Nero test message', translate('Nero test message'))
  end)

  it('stops at a C entry in LANGUAGE', function()
    install_catalogs()
    if not check_translations() then
      return
    end
    for _, language in ipairs({ 'C:de', 'C.UTF-8:de', 'POSIX:de' }) do
      start_installed({ LANGUAGE = language })
      eq('Nero test message', translate('Nero test message'))
    end

    start_installed({ LANGUAGE = 'fr:C:de' })
    eq('Message de test Nero', translate('Nero test message'))
    eq('Nero message only in German', translate('Nero message only in German'))
  end)

  it('does not translate in the C locale', function()
    install_catalogs()
    if not check_translations() then
      return
    end
    start({ LANG = 'C', LANGUAGE = 'de' })
    eq('Nero test message', translate('Nero test message'))
  end)

  it('does not translate when the locale is C.UTF-8 or cannot be set', function()
    install_catalogs()
    if not check_translations() then
      return
    end
    start({ LC_ALL = 'C.UTF-8', LANG = 'C.UTF-8', LANGUAGE = 'de' })
    eq('Nero test message', translate('Nero test message'))

    start({
      LC_ALL = 'nero_LOCALE_THAT_DOES_NOT_EXIST',
      LANG = installed_locale,
      LANGUAGE = 'de',
    })
    eq('Nero test message', translate('Nero test message'))
  end)
end)
