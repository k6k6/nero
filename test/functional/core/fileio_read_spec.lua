local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local describe, it, before_each, after_each = t.describe, t.it, t.before_each, t.after_each
local eq = t.eq
local path

describe('file read batches', function()
  before_each(function()
    n.clear()
    path = t.tmpname()
  end)

  after_each(function()
    os.remove(path)
  end)

  local function edit(bytes, args)
    t.write_file(path, bytes)
    n.command('edit ' .. (args or '') .. ' ' .. n.fn.fnameescape(path))
  end

  it('keeps empty lines, NULs and an unfinished final line across read blocks', function()
    local first = string.rep('x', 0x10000 - 1)
    local long = string.rep('y', 0x20000 + 13)
    edit(first .. '\n\n' .. long .. '\0tail\n\nlast\0byte')
    eq({ first, '', long .. '\0tail', '', 'last\0byte' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    eq(false, n.api.nvim_get_option_value('endofline', { buf = 0 }))
  end)

  it('keeps CRLF pairs spanning read blocks', function()
    -- Detect DOS format before the first read ends between CR and LF.
    local first = string.rep('a', 0x10000 - 9)
    edit('header\r\n' .. first .. '\r\n\r\nlast\r\n')
    eq({ 'header', first, '', 'last' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    eq('dos', n.api.nvim_get_option_value('fileformat', { buf = 0 }))
  end)

  it('keeps UTF-8 characters spanning read blocks', function()
    local first = string.rep('a', 0x10000 - 1) .. '你🙂'
    edit(first .. '\nlast\n')
    eq({ first, 'last' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    eq('utf-8', n.api.nvim_get_option_value('fileencoding', { buf = 0 }))
  end)

  it('discards inserted batches when retrying a different encoding', function()
    n.command('set fileencodings=utf-8,latin1')
    local prefix = string.rep('a line\n', 20000)
    edit(prefix .. 'caf\233\n')
    eq(20001, n.api.nvim_buf_line_count(0))
    eq({ 'a line' }, n.api.nvim_buf_get_lines(0, 0, 1, true))
    eq({ 'a line', 'café' }, n.api.nvim_buf_get_lines(0, -3, -1, true))
    eq('latin1', n.api.nvim_get_option_value('fileencoding', { buf = 0 }))
  end)

  for _, case in ipairs({
    { bad = 'keep', text = 'a\255b', tail = 'last\226\130' },
    { bad = 'drop', text = 'ab', tail = 'last' },
    { bad = '?', text = 'a?b', tail = 'last??' },
  }) do
    it('preserves invalid and incomplete bytes with ++bad=' .. case.bad, function()
      edit(string.rep('ok\n', 23000) .. 'a\255b\nlast\226\130', '++enc=utf-8 ++bad=' .. case.bad)
      eq(23002, n.api.nvim_buf_line_count(0))
      eq({ 'ok', case.text, case.tail }, n.api.nvim_buf_get_lines(0, -4, -1, true))
      eq(false, n.api.nvim_get_option_value('endofline', { buf = 0 }))
    end)
  end

  it('keeps invalid UTF-8 and NULs in binary input', function()
    edit('a\255\0b\r\nlast', '++bin')
    eq({ 'a\255\0b\r', 'last' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    eq(false, n.api.nvim_get_option_value('endofline', { buf = 0 }))
  end)

  it('discards inserted batches when retrying mixed line endings as unix', function()
    n.command('set fileformats=dos,unix')
    edit(string.rep('dos\r\n', 20000) .. 'unix\n')
    eq(20001, n.api.nvim_buf_line_count(0))
    eq({ 'dos\r' }, n.api.nvim_buf_get_lines(0, 0, 1, true))
    eq({ 'dos\r', 'unix' }, n.api.nvim_buf_get_lines(0, -3, -1, true))
    eq('unix', n.api.nvim_get_option_value('fileformat', { buf = 0 }))
  end)

  it('converts UTF-16 input across read blocks', function()
    n.command('set fileencodings=ucs-bom,utf-8')
    edit('\255\254' .. string.rep('a\0\n\0', 20000) .. '\96\79\125\89\n\0')
    eq(20001, n.api.nvim_buf_line_count(0))
    eq({ 'a' }, n.api.nvim_buf_get_lines(0, 0, 1, true))
    eq({ 'a', '你好' }, n.api.nvim_buf_get_lines(0, -3, -1, true))
    eq('utf-16le', n.api.nvim_get_option_value('fileencoding', { buf = 0 }))
  end)

  it('inserts batches in the middle of a buffer and undoes the whole read', function()
    t.write_file(path, string.rep('inserted\n', 10000))
    n.api.nvim_buf_set_lines(0, 0, -1, true, { 'first', 'last' })
    n.command('1read ' .. n.fn.fnameescape(path))
    eq(10002, n.api.nvim_buf_line_count(0))
    eq({ 'first', 'inserted' }, n.api.nvim_buf_get_lines(0, 0, 2, true))
    eq({ 'inserted', 'last' }, n.api.nvim_buf_get_lines(0, -3, -1, true))
    n.command('undo')
    eq({ 'first', 'last' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    n.command('redo')
    eq(10002, n.api.nvim_buf_line_count(0))
  end)

  it('preserves pending global marks when reading before marked lines', function()
    t.write_file(path, string.rep('inserted\n', 1000))
    n.api.nvim_buf_set_lines(0, 0, -1, true, { 'marked', 'middle', 'marked' })
    n.command('global/^marked/read ' .. n.fn.fnameescape(path))
    eq(2003, n.api.nvim_buf_line_count(0))
    eq({ 'marked', 'inserted' }, n.api.nvim_buf_get_lines(0, 0, 2, true))
    eq({ 'middle', 'marked', 'inserted' }, n.api.nvim_buf_get_lines(0, 1001, 1004, true))
  end)

  it('honors pre-read options and exposes all batches to post-read callbacks', function()
    n.exec([[
      let g:reads = []
      autocmd BufReadPre * setlocal fileencoding=latin1 | set fileencodings= fileformats=mac
      autocmd BufReadPost * call add(g:reads, [line('$'), getline(1), getline('$'), &fileformat])
    ]])
    edit(string.rep('caf\233\r', 20000) .. 'fin\r')
    eq({ { 20001, 'café', 'fin', 'mac' } }, n.eval('g:reads'))
  end)

  it('checks for interruption after committing a read block', function()
    t.write_file(path, string.rep('a line\n', 100000))
    n.command('set fileencodings=utf-8')
    n.exec_lua(function()
      vim.api.nvim_create_autocmd('BufReadPre', {
        once = true,
        callback = function()
          -- A zero-delay native timer fires at the first input poll in readfile().
          -- It does not depend on a wall-clock delay or another process racing I/O.
          local timer = assert(vim.uv.new_timer())
          timer:start(0, 0, function()
            timer:stop()
            timer:close()
            _G.file_read_interrupted = true
            vim.api.nvim_input('\003')
          end)
        end,
      })
    end)
    local ok, err = pcall(n.command, 'edit ' .. n.fn.fnameescape(path))
    eq(false, ok)
    t.matches('Keyboard interrupt', err)
    eq(true, n.exec_lua('return _G.file_read_interrupted'))
    eq(math.floor(0x10000 / 7), n.api.nvim_buf_line_count(0))
    eq({ 'a line' }, n.api.nvim_buf_get_lines(0, -2, -1, true))
  end)
end)
