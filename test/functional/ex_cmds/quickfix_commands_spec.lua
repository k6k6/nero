local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each, after_each, finally =
  t.describe, t.it, t.before_each, t.after_each, t.finally
local feed = n.feed
local eq = t.eq
local pcall_err = t.pcall_err
local clear = n.clear
local fn = n.fn
local command = n.command
local write_file = t.write_file
local api = n.api
local source = n.source

local file_base = 'Xtest-functional-ex_cmds-quickfix_commands'

local function eq_qflist(expected, actual)
  eq(
    vim.tbl_map(function(entry)
      return vim.tbl_extend('force', {
        end_col = 0,
        end_lnum = 0,
        module = '',
        nr = -1,
        pattern = '',
        type = '',
        valid = 1,
        vcol = 0,
      }, entry)
    end, expected),
    actual
  )
end

before_each(clear)

for _, c in ipairs({ 'l', 'c' }) do
  local file = ('%s.%s'):format(file_base, c)
  local filecmd = c .. 'file'
  local getfcmd = c .. 'getfile'
  local addfcmd = c .. 'addfile'
  local getlist = (c == 'c') and fn.getqflist or function()
    return fn.getloclist(0)
  end

  describe((':%s*file commands'):format(c), function()
    before_each(function()
      write_file(
        file,
        ([[
        %s-1.res:700:10:Line 700
        %s-2.res:800:15:Line 800
      ]]):format(file, file)
      )
    end)
    after_each(function()
      os.remove(file)
    end)

    it('work', function()
      command(('%s %s'):format(filecmd, file))
      local list = {
        { lnum = 700, col = 10, text = 'Line 700', bufnr = 2 },
        { lnum = 800, col = 15, text = 'Line 800', bufnr = 3 },
      }
      eq_qflist(list, getlist())
      eq(('%s-1.res'):format(file), fn.bufname(list[1].bufnr))
      eq(('%s-2.res'):format(file), fn.bufname(list[2].bufnr))

      -- Run cfile/lfile from a modified buffer
      command('set nohidden')
      command('enew!')
      api.nvim_buf_set_lines(0, 1, 1, true, { 'Quickfix' })
      eq(
        ('Vim(%s):E37: No write since last change (add ! to override)'):format(filecmd),
        pcall_err(command, ('%s %s'):format(filecmd, file))
      )

      write_file(
        file,
        ([[
        %s-3.res:900:30:Line 900
      ]]):format(file)
      )
      command(('%s %s'):format(addfcmd, file))
      list[#list + 1] = { lnum = 900, col = 30, text = 'Line 900', bufnr = 5 }
      eq_qflist(list, getlist())
      eq(('%s-3.res'):format(file), fn.bufname(list[3].bufnr))

      write_file(
        file,
        ([[
        %s-1.res:222:77:Line 222
        %s-2.res:333:88:Line 333
      ]]):format(file, file)
      )
      command('enew!')
      command(('%s %s'):format(getfcmd, file))
      list = {
        { lnum = 222, col = 77, text = 'Line 222', bufnr = 2 },
        { lnum = 333, col = 88, text = 'Line 333', bufnr = 3 },
      }
      eq_qflist(list, getlist())
      eq(('%s-1.res'):format(file), fn.bufname(list[1].bufnr))
      eq(('%s-2.res'):format(file), fn.bufname(list[2].bufnr))
    end)
  end)
end

describe('quickfix', function()
  it('location-list update on buffer modification', function()
    source([[
        new
        setl bt=nofile
        let lines = ['Line 1', 'Line 2', 'Line 3', 'Line 4', 'Line 5']
        call append(0, lines)
        new
        setl bt=nofile
        call append(0, lines)
        let qf_item = {
          \ 'lnum': 4,
          \ 'text': "This is the error line.",
          \ }
        let qf_item['bufnr'] = bufnr('%')
        call setloclist(0, [qf_item])
        wincmd p
        let qf_item['bufnr'] = bufnr('%')
        call setloclist(0, [qf_item])
        1del _
        call append(0, ['New line 1', 'New line 2', 'New line 3'])
        silent ll
    ]])
    eq({ 0, 6, 1, 0, 1 }, fn.getcurpos())
  end)

  it('BufAdd does not cause E16 when reusing quickfix buffer #18135', function()
    local file = file_base .. '_reuse_qfbuf_BufAdd'
    write_file(file, ('\n'):rep(100) .. 'foo')
    finally(function()
      os.remove(file)
    end)
    source([[
      set grepprg=internal
      autocmd BufAdd * call and(0, 0)
      autocmd QuickFixCmdPost grep ++nested cclose | cwindow
    ]])
    command('grep foo ' .. file)
    command('grep foo ' .. file)
  end)

  it('buffer can be changed in its FileType and BufReadPost autocommands', function()
    source([[
      call setqflist([{'filename': 'a.txt', 'lnum': 1, 'text': 'one'},
            \ {'filename': 'b.txt', 'lnum': 2, 'text': 'two'}])
      func Change()
        setlocal modifiable
        exe g:cmd
        let g:result = {'lines': getline(1, '$'), 'ff': &l:ff, 'fenc': &l:fenc}
        setlocal nomodifiable
      endfunc
    ]])
    local function change(event, cmd)
      api.nvim_set_var('cmd', cmd)
      command('autocmd ' .. event .. ' ++once call Change()')
      command('copen')
      command('cclose')
      return api.nvim_get_var('result')
    end
    -- The example in ":help quickfix-window".
    local number = [[g/^/s//\=line(".") .. " "/]]
    local numbered = { '1 a.txt|1| one', '2 b.txt|2| two' }
    eq(numbered, change('FileType qf', number).lines)
    eq(numbered, change('BufReadPost quickfix', number).lines)
    eq({ 'b.txt|2| two' }, change('BufReadPost quickfix', 'normal! dd').lines)
    -- Reindenting leaves these lines unchanged.
    eq({ 'a.txt|1| one', 'b.txt|2| two' }, change('BufReadPost quickfix', 'normal! ==').lines)
    eq({ 'zztxt|1| one', 'b.txt|2| two' }, change('BufReadPost quickfix', 'normal! Rzz').lines)
    eq({ 'yytxt|1| one', 'b.txt|2| two' }, change('BufReadPost quickfix', 'normal! gRyy').lines)
    eq('mac', change('BufReadPost quickfix', 'setlocal fileformat=mac').ff)
    eq('latin1', change('BufReadPost quickfix', 'setlocal fileencoding=latin1').fenc)
  end)

  it('jump message does not scroll with cmdheight=0 and shm+=O #29597', function()
    local screen = Screen.new(40, 6)
    command('set cmdheight=0')
    local file = file_base .. '_reuse_qfbuf_BufAdd'
    write_file(file, 'foobar')
    finally(function()
      os.remove(file)
    end)
    command('vimgrep /foo/gj ' .. file)
    feed(':cc<CR>')
    screen:expect([[
      ^foobar                                  |
      {1:~                                       }|*4
      (1 of 1): foobar                        |
    ]])
  end)

  it(
    'parallel :vimgrep, :global, and matchfuzzypos preserve exact ordering on large buffers',
    function()
      n.exec_lua(function()
        vim.cmd(
          'enew! | file Xtest_parallel_vgr | setlocal buftype=nofile noswapfile undolevels=-1'
        )
        local lines = {}
        for i = 1, 9000 do
          if i % 150 == 0 then
            lines[i] = string.format('line %05d: [MARKER] alpha_%d beta_%d', i, i, i * 2)
          else
            lines[i] = string.format('line %05d: ordinary payload %d', i, i)
          end
        end
        vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)

        vim.cmd('silent vimgrep /alpha_[0-9]\\+ beta_[0-9]\\+$/gj %')
        local qf = vim.fn.getqflist()
        assert(#qf == 60, 'expected 60 regex vimgrep matches, got ' .. #qf)
        assert(qf[1].lnum == 150 and qf[1].col == 22)
        assert(qf[60].lnum == 9000 and qf[60].col == 22)

        vim.cmd('silent vimgrep /MARKER beta/fj %')
        local qf_fuz = vim.fn.getqflist()
        assert(#qf_fuz == 60, 'expected 60 fuzzy vimgrep matches, got ' .. #qf_fuz)
        assert(qf_fuz[1].lnum == 150 and qf_fuz[60].lnum == 9000)

        local fuz_res = vim.fn.matchfuzzypos(lines, 'MARKER alpha')
        assert(#fuz_res[1] == 60, 'expected 60 matchfuzzypos results, got ' .. #fuz_res[1])

        vim.cmd('silent global/\\[MARKER\\]/d _')
        assert(vim.api.nvim_buf_line_count(0) == 8940)

        -- Nested :vimgrep inside \= substitute expression must not clobber outer submatch(1)/submatch(2)
        vim.cmd(
          [[1s#\(line \)\([0-9]\+\)#\=[execute('silent 5vimgrep /ordinary/gj %'), submatch(2) .. '-' .. submatch(1)][1]#]]
        )
        assert(
          vim.api.nvim_buf_get_lines(0, 0, 1, false)[1] == '00001-line : ordinary payload 1',
          'nested vimgrep clobbered outer substitute submatches'
        )
      end)
    end
  )

  it(':vimgrep /f reports byte columns and resumes after each match', function()
    command('enew! | file Xtest_vgr_composing | setlocal buftype=nofile noswapfile')
    local function cols(pat, nlines, line)
      -- U+0301 COMBINING ACUTE ACCENT after the first "e".
      line = line or 'e\204\129te getLine'
      api.nvim_buf_set_lines(0, 0, -1, false, fn['repeat']({ line }, nlines))
      command('silent vimgrep ' .. pat .. 'j %')
      local result = {}
      for _, entry in ipairs(fn.getqflist()) do
        result[entry.col] = (result[entry.col] or 0) + 1
      end
      return result
    end
    eq({ [7] = 1 }, cols('/gl/f', 1))
    eq({ [4] = 1, [9] = 1 }, cols('/te/fg', 1))
    -- Large buffers are scanned in parallel.
    eq({ [7] = 9000 }, cols('/gl/f', 9000))
    eq({ [4] = 9000, [9] = 9000 }, cols('/te/fg', 9000))
    -- U+0644 ARABIC LETTER LAM and U+0627 ARABIC LETTER ALEF combine with 'arabicshape'.
    local lam_alef_x = '\217\132\216\167x'
    for _, nlines in ipairs({ 1, 9000 }) do
      command('set arabicshape')
      eq({ [5] = nlines }, cols('/x/f', nlines, lam_alef_x))
      command('set noarabicshape')
      eq({ [5] = nlines }, cols('/x/f', nlines, lam_alef_x))
      eq({ [8] = nlines, [12] = nlines }, cols('/gl/fg', nlines, 'ééé gl  gl'))
      eq({ [1] = nlines, [5] = nlines }, cols('/é/fg', nlines, 'é  é'))
      -- Words match independently; 'b' is the jump location even when 'a' precedes it.
      eq({ [6] = nlines }, cols('/b a/fg', nlines, 'é a b'))
    end
  end)

  it(":vimgrep /f tests keyword characters with the current buffer's 'iskeyword'", function()
    local file = file_base .. '_vgr_iskeyword'
    finally(function()
      os.remove(file)
    end)
    local function cols(nlines)
      -- "#" after "." scores a word bonus only when it is a keyword character.
      write_file(file, ('#.#\n'):rep(nlines))
      command('silent vimgrep /#/fj ' .. file)
      local result = {}
      for _, entry in ipairs(fn.getqflist()) do
        result[entry.col] = (result[entry.col] or 0) + 1
      end
      return result
    end
    command('setlocal iskeyword+=#')
    eq({ [1] = 1 }, cols(1))
    -- Large buffers are scanned in parallel.
    eq({ [1] = 9000 }, cols(9000))
    command('set iskeyword+=# | setlocal iskeyword-=#')
    eq({ [3] = 1 }, cols(1))
    eq({ [3] = 9000 }, cols(9000))
  end)

  it(':vimgrep /f folds case outside ASCII the same way in large buffers', function()
    -- The C locale does not change case mapping, which uses built-in tables.
    clear({ env = { LANG = 'C', LC_ALL = 'C' } })
    command('enew! | file Xtest_vgr_case | setlocal buftype=nofile noswapfile')
    local function texts(pat, len)
      local lines = {}
      for _ = 1, len do
        vim.list_extend(lines, { 'éa', 'Éa', '𐐀a', '𐐨a' })
      end
      api.nvim_buf_set_lines(0, 0, -1, false, lines)
      command('silent vimgrep /' .. pat .. '/fj %')
      local result = {}
      for _, entry in ipairs(fn.getqflist()) do
        result[entry.text] = (result[entry.text] or 0) + 1
      end
      return result
    end
    -- Large buffers are scanned in parallel.
    for _, len in ipairs({ 1, 2250 }) do
      eq({ ['éa'] = len, ['Éa'] = len }, texts('éa', len))
      eq({ ['𐐀a'] = len, ['𐐨a'] = len }, texts('𐐨a', len))
    end
  end)
end)

it('pure single-line :vimgrep preserves repeated matches and limits across engines', function()
  api.nvim_buf_set_name(0, file_base .. '.multimatch')
  api.nvim_buf_set_lines(0, 0, -1, false, {
    ('a-aa-漢漢-'):rep(32),
    'a',
    'b',
    'AA aaaa 0123 45',
  })
  for _, pattern in ipairs({ [[a\+]], [[\(a\)\1]], [[\ca\+]], [[漢\+]], [[[0-9]\+]], [[a\nb]] }) do
    for _, args in ipairs({ { '', 'gj' }, { '3', 'gj' }, { '', 'j' } }) do
      local expected
      for _, engine in ipairs({ 1, 2, 0 }) do
        command('set regexpengine=' .. engine)
        command(('silent %svimgrep /%s/%s %%'):format(args[1], pattern, args[2]))
        local actual = vim.tbl_map(function(item)
          return { item.lnum, item.col, item.end_lnum, item.end_col, item.text }
        end, fn.getqflist())
        if expected then
          eq(expected, actual)
        else
          expected = actual
        end
      end
    end
  end
end)

it(':vimgrep can specify Unicode pattern without delimiters', function()
  eq(
    'Vim(vimgrep):E480: No match: →',
    pcall_err(command, 'vimgrep → test/functional/fixtures/tty-test.rs')
  )
  local screen = Screen.new(40, 6)
  screen:set_default_attr_ids({
    [0] = { bold = true, foreground = Screen.colors.Blue }, -- NonText
    [1] = { reverse = true }, -- IncSearch
  })
  feed('i→<Esc>:vimgrep →')
  screen:expect([[
    {1:→}                                       |
    {0:~                                       }|*4
    :vimgrep →^                              |
  ]])
end)
