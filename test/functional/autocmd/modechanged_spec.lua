local t = require('test.testutil')
local n = require('test.functional.testnvim')()

local describe, it, before_each = t.describe, t.it, t.before_each
local clear, eval, eq = n.clear, n.eval, t.eq
local feed, command = n.feed, n.command
local exec_lua = n.exec_lua
local api = n.api

describe('ModeChanged', function()
  before_each(function()
    clear()
  end)

  it('picks up terminal mode changes', function()
    command('let g:count = 0')
    command('au ModeChanged * let g:event = copy(v:event)')
    command('au ModeChanged * let g:count += 1')

    command('term')
    feed('i')
    eq({
      old_mode = 'nt',
      new_mode = 't',
    }, eval('g:event'))
    feed('<c-\\><c-n>')
    eq({
      old_mode = 't',
      new_mode = 'nt',
    }, eval('g:event'))
    eq(3, eval('g:count'))
    command('bd!')

    -- v:event is cleared after the autocommand is done
    eq({}, eval('v:event'))
  end)

  it('does not repeatedly trigger for scheduled callback', function()
    exec_lua([[
      vim.g.s_count = 0
      vim.g.s_mode = ""
      vim.g.t_count = 0
      vim.g.t_mode = ""
      vim.api.nvim_create_autocmd("ModeChanged", {
        callback = function()
          vim.g.s_count = vim.g.s_count + 1
          vim.g.s_mode = vim.api.nvim_get_mode().mode
          vim.schedule(function()
            vim.g.t_count = vim.g.t_count + 1
            vim.g.t_mode = vim.api.nvim_get_mode().mode
          end)
        end,
      })
    ]])

    feed('d')
    eq(1, eval('g:s_count'))
    eq('no', eval('g:s_mode'))
    eq(1, eval('g:t_count'))
    eq('no', eval('g:t_mode'))

    feed('<Esc>')
    eq(2, eval('g:s_count'))
    eq('n', eval('g:s_mode'))
    eq(2, eval('g:t_count'))
    eq('n', eval('g:t_mode'))
  end)

  describe('after autocommands were blocked', function()
    local ns

    before_each(function()
      ns = api.nvim_create_namespace('nvim.multicursor')
      command('let g:log = []')
      command(
        [[au ModeChanged * call add(g:log, v:event.old_mode .. ':' .. v:event.new_mode .. (v:cascading ? '*' : ''))]]
      )
    end)

    local function setup(cursors)
      api.nvim_buf_clear_namespace(0, ns, 0, -1)
      api.nvim_buf_set_lines(0, 0, -1, true, { 'one two', 'two three', 'three four' })
      api.nvim_win_set_cursor(0, { 1, 0 })
      command('let g:log = []')
      if cursors then
        api.nvim_buf_set_extmark(0, ns, 1, 0, {})
        api.nvim_buf_set_extmark(0, ns, 2, 0, {})
      end
    end

    it('reports a multicursor Insert-mode edit once', function()
      -- Saves 'relativenumber' on entering Insert mode and restores it on leaving.
      command('au ModeChanged *:i let g:rnu = &l:rnu | setlocal nornu')
      command('au ModeChanged i:* let &l:rnu = g:rnu')
      command([[inoremap <F3> <Cmd>call add(g:log, 'mode=' .. mode(1))<CR>]])
      -- The edit is replayed at the other cursors with autocommands blocked.
      for _, case in ipairs({
        { 'ia<Esc>', { 'n:i', 'i:n' }, { 'aone two', 'atwo three', 'athree four' } },
        {
          'ia<F3>b<Esc>',
          { 'n:i', 'mode=i', 'i:n' },
          { 'abone two', 'abtwo three', 'abthree four' },
        },
        { 'cwX<Esc>', { 'n:no', 'no:i', 'i:n' }, { 'X two', 'X three', 'X four' } },
      }) do
        local keys, events, lines = case[1], case[2], case[3]
        for _, cursors in ipairs({ false, true }) do
          local msg = keys .. (cursors and ' with cursors' or '')
          setup(cursors)
          command('setlocal relativenumber')
          feed(keys)
          eq(events, eval('g:log'), msg)
          eq(true, api.nvim_get_option_value('relativenumber', {}), msg)
          if cursors then
            eq(lines, api.nvim_buf_get_lines(0, 0, -1, true), msg)
          end
        end
      end
    end)

    it('still reports the mode changes of replays that run autocommands', function()
      -- Replaying these edits at the other cursors runs autocommands, with v:cascading set.
      for _, case in ipairs({
        { '3iZ<Esc>', { 'n:i', 'i:n', 'n:i*', 'i:n*', 'n:i*', 'i:n*' } },
        { 'x', { 'n:no', 'no:n', 'n:no*', 'no:n*', 'n:no*', 'no:n*' } },
      }) do
        setup(true)
        feed(case[1])
        eq(case[2], eval('g:log'), case[1])
      end
    end)

    it('reports leaving Operator-pending mode after zq places cursors', function()
      -- zq places the cursors with autocommands blocked.
      for _, case in ipairs({
        { 'zqw', { 'n:no', 'no:n' } },
        { 'Vjzqw<Esc>', { 'n:V', 'V:n', 'n:no', 'no:n' } },
      }) do
        setup(false)
        feed(case[1])
        eq(case[2], eval('g:log'), case[1])
        eq(true, #api.nvim_buf_get_extmarks(0, ns, 0, -1, {}) > 0, case[1])
      end
    end)

    it('reports leaving the command line after a preview runs :normal', function()
      -- The preview runs with autocommands blocked, and its changes are undone.
      exec_lua(function()
        local function norm(o)
          vim.cmd('normal! ' .. o.args)
        end
        vim.api.nvim_create_user_command('Norm', norm, {
          nargs = 1,
          preview = function(o)
            vim.g.previews = vim.g.previews + 1
            norm(o)
            return 1
          end,
        })
      end)
      for _, icm in ipairs({ 'nosplit', '' }) do
        api.nvim_set_option_value('inccommand', icm, {})
        setup(false)
        command('let g:previews = 0')
        feed(':Norm Ax')
        n.poke_eventloop()
        feed('<CR>')
        eq({ 'n:c', 'c:n', 'n:i', 'i:n' }, eval('g:log'), icm)
        eq(icm ~= '', eval('g:previews') > 0, icm)
        eq('one twox', api.nvim_get_current_line(), icm)
      end
    end)
  end)

  describe('reports the new mode of the previous event as old_mode', function()
    before_each(function()
      api.nvim_create_augroup('Test', {})
      command('let g:log = []')
      command([[au ModeChanged * call add(g:log, v:event.old_mode .. ':' .. v:event.new_mode)]])
    end)

    -- Types `keys` with only `listener` in the Test group. A list of keys is
    -- typed one key at a time.
    local function run(listener, keys, log, errmsg)
      api.nvim_buf_set_lines(0, 0, -1, true, { 'one two three four' })
      api.nvim_win_set_cursor(0, { 1, 0 })
      command('au! Test')
      if listener then
        command('au Test ' .. listener)
      end
      command([[let g:log = [] | let v:errmsg = '']])
      keys = type(keys) == 'table' and keys or { keys }
      for _, key in ipairs(keys) do
        feed(key)
        n.poke_eventloop()
      end
      eq(log, eval('g:log'), table.concat(keys))
      eq(errmsg or '', eval('v:errmsg'), table.concat(keys))
    end

    it('in the events of nested listeners', function()
      -- Reads a line when Insert mode starts.
      run([[ModeChanged n:i ++nested call input('')]], 'iabc<CR>xy<Esc>', {
        'n:i',
        'i:c',
        'c:i',
        'i:n',
      })
      -- Keeps Normal mode when Insert mode ends.
      run([[ModeChanged i:* ++nested call add(g:log, 'zz') | normal! zz]], 'i<Esc>', {
        'n:i',
        'i:n',
        'zz',
      })
      -- Starts Visual mode when Insert mode ends.
      run('ModeChanged i:n ++once ++nested normal! v', 'i<Esc><Esc>', {
        'n:i',
        'i:n',
        'n:v',
        'v:n',
      })
    end)

    it('after a mode change where the event did not run', function()
      local log = { 'n:c', 'c:n', 'n:v', 'v:n' }
      run(nil, ':noautocmd normal! v<CR><Esc>', log)
      run(nil, [[:set ei=ModeChanged | exe 'normal! v' | set ei=<CR><Esc>]], log)
      -- Without ++nested.
      run('User Plain normal! v', ':doautocmd User Plain<CR><Esc>', log)
      run('ModeChanged i:n ++once normal! v', 'i<Esc><Esc>', { 'n:i', 'i:n', 'n:v', 'v:n' })
      -- The innermost of ten nested autocommands exceeds the nesting limit.
      run(
        [[User Deep ++nested let g:depth += 1 | if g:depth < 10 | doautocmd <nomodeline> User Deep | else | exe "normal! v" | endif]],
        ':let g:depth = 0 | doautocmd User Deep<CR><Esc>',
        log,
        'E218: Autocommand nesting too deep'
      )
    end)

    it('without a mode change undone where the event did not run', function()
      -- Saves 'relativenumber' on entering Insert mode and restores it on leaving.
      command('au ModeChanged *:i let g:rnu = &l:rnu | setlocal nornu')
      command('au ModeChanged i:* let &l:rnu = g:rnu')
      command([[cnoremap <F2> <Cmd>noautocmd exe "normal! axy\e"<CR>]])
      command([[inoremap <F2> <Cmd>noautocmd exe "normal! dw"<CR>]])
      command('setlocal relativenumber')
      run(nil, ':let x<F2><Esc>', { 'n:c', 'c:n' })
      eq('oxyne two three four', api.nvim_get_current_line())
      run(nil, 'i<F2>z<Esc>', { 'n:i', 'i:n' })
      eq('ztwo three four', api.nvim_get_current_line())
      eq(true, api.nvim_get_option_value('relativenumber', {}))
      -- Without ++nested, keeps the cursor line centered while typing.
      -- CursorMovedI waits for typeahead: type one key at a time.
      run(
        [[CursorMovedI * call add(g:log, 'moved') | normal! zz]],
        { 'i', 'x', 'y', '<Esc>' },
        { 'n:i', 'moved', 'moved', 'i:n' }
      )
      eq('xyone two three four', api.nvim_get_current_line())
      eq(true, api.nvim_get_option_value('relativenumber', {}))
    end)
  end)

  describe('reports the return to the mode :normal was called from', function()
    before_each(function()
      n.exec([[
        let g:log = []
        au ModeChanged * call add(g:log, v:event.old_mode .. ':' .. v:event.new_mode)
        " Saves 'relativenumber' on entering Insert mode and restores it on leaving.
        au ModeChanged *:i let g:rnu = &l:rnu | setlocal nornu
        au ModeChanged i:* let &l:rnu = g:rnu
        " Records mode(1) where :normal or :emenu has returned.
        func Mark()
          call add(g:log, 'mode=' .. mode(1))
        endfunc
        func Emenu()
          emenu Test.Foo
          call Mark()
        endfunc
        nmenu Test.Foo dw
        cnoremap <F2> <Cmd>exe "normal! axy\e" <Bar> call Mark()<CR>
        inoremap <F2> <Cmd>exe "normal! dw" <Bar> call Mark()<CR>
        onoremap <F2> <Cmd>exe "normal! w" <Bar> call Mark()<CR>
        inoremap <F3> <Cmd>call Emenu()<CR>
      ]])
    end)

    local function run(keys, log, line)
      api.nvim_buf_set_lines(0, 0, -1, true, { 'one two three four' })
      api.nvim_win_set_cursor(0, { 1, 0 })
      command('setlocal relativenumber | let g:log = []')
      feed(keys)
      eq(log, eval('g:log'), keys)
      eq(line, api.nvim_get_current_line(), keys)
      eq(true, api.nvim_get_option_value('relativenumber', {}), keys)
    end

    it('when the command returns', function()
      run(
        ':let x<F2><Esc>',
        { 'n:c', 'c:i', 'i:n', 'n:c', 'mode=c', 'c:n' },
        'oxyne two three four'
      )
      run('i<F2><Esc>', { 'n:i', 'i:no', 'no:n', 'n:i', 'mode=i', 'i:n' }, 'two three four')
      run('R<F2><Esc>', { 'n:R', 'R:no', 'no:n', 'n:R', 'mode=R', 'R:n' }, 'two three four')
      run('d<F2>', { 'n:no', 'no:n', 'n:no', 'mode=no', 'no:n' }, 'two three four')
      run("a<C-O>:exe 'normal! dw' | call Mark()<CR><Esc>", {
        'n:i',
        'i:niI',
        'niI:c',
        'c:niI',
        'niI:n',
        'n:no',
        'no:n',
        'n:niI',
        'mode=niI',
        'niI:i',
        'i:n',
      }, 'otwo three four')
      -- :emenu from a script runs the menu like :normal.
      run('i<F3><Esc>', { 'n:i', 'i:no', 'no:n', 'n:i', 'mode=i', 'i:n' }, 'two three four')
      -- Called from Normal mode, there is no return to report.
      run(
        ":exe 'normal! dw' | call Mark()<CR>",
        { 'n:c', 'c:n', 'n:no', 'no:n', 'mode=n' },
        'two three four'
      )
    end)

    it('before the next key when a callback runs it in Insert mode', function()
      feed('i')
      exec_lua(function()
        vim.cmd('normal! zb')
      end)
      eq({ 'n:i', 'i:n', 'n:i' }, eval('g:log'))
      eq('i', eval('mode(1)'))
      feed('<Esc>')
      eq({ 'n:i', 'i:n', 'n:i', 'i:n' }, eval('g:log'))
    end)
  end)
end)
