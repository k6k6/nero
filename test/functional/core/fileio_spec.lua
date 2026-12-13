local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')
local describe, it, before_each, after_each = t.describe, t.it, t.before_each, t.after_each
local uv = vim.uv

local assert_log = t.assert_log
local assert_nolog = t.assert_nolog
local clear = n.clear
local command = n.command
local eq = t.eq
local neq = t.neq
local ok = t.ok
local pcall_err = t.pcall_err
local feed = n.feed
local fn = n.fn
local nvim_prog = n.nvim_prog
local request = n.request
local retry = t.retry
local rmdir = n.rmdir
local matches = t.matches
local api = n.api
local mkdir = t.mkdir
local sleep = vim.uv.sleep
local read_file = t.read_file
local trim = vim.trim
local currentdir = n.fn.getcwd
local assert_alive = n.assert_alive
local check_close = n.check_close
local expect_exit = n.expect_exit
local write_file = t.write_file
local feed_command = n.feed_command
local skip = t.skip
local is_os = t.is_os
local set_session = n.set_session

describe('fileio', function()
  before_each(function() end)
  after_each(function()
    check_close()
    os.remove('Xtest_startup_shada')
    os.remove('Xtest_startup_file1')
    os.remove('Xtest_startup_file1~')
    os.remove('Xtest_startup_file2')
    os.remove('Xtest_startup_file2~')
    os.remove('Xtest_тест.md')
    os.remove('Xtest-u8-int-max')
    os.remove('Xtest_fileio_chunks')
    os.remove('Xtest-long-line')
    os.remove('Xtest-overwrite-forced')
    os.remove('Xtest-reload')
    rmdir('Xtest_startup_swapdir')
    rmdir('Xtest_backupdir')
    rmdir('Xtest_backupdir with spaces')
    rmdir('Xtest_rename_dir')
    rmdir('Xtest_rename_dest')
  end)

  local args = { '--clean', '--cmd', 'set nofsync directory=Xtest_startup_swapdir' }

  it('keeps decoded lines and undo across first edits of a loaded file', function()
    clear()
    local path = 'Xtest_startup_file1'
    local lines = {}
    for i = 1, 1500 do
      lines[i] = ('%04d'):format(i) .. string.rep('x', 90)
    end
    lines[400], lines[800], lines[1200] = '', 'a\0b', string.rep('z', 70000)
    local file = assert(io.open(path, 'wb'))
    file:write(table.concat(lines, '\r\n'))
    file:close()
    command('edit ' .. path)
    eq('dos', n.eval('&fileformat'))
    eq(lines, api.nvim_buf_get_lines(0, 0, -1, true))
    for _, edit in ipairs({
      { 399, 400, { 'replaced' } },
      { 799, 799, { 'inserted', '' } },
      { 1198, 1201, {} },
    }) do
      api.nvim_buf_set_lines(0, edit[1], edit[2], true, edit[3])
      eq(edit[3], api.nvim_buf_get_lines(0, edit[1], edit[1] + #edit[3], true))
      command('undo')
      eq(lines, api.nvim_buf_get_lines(0, 0, -1, true))
    end
    command('setlocal nofixendofline')
    command('write! Xtest_startup_file2')
    eq(read_file(path), read_file('Xtest_startup_file2'))
  end)

  --- Starts a new nvim session and returns an attached screen.
  local function startup()
    local argv = vim.iter({ args, '--embed' }):flatten():totable()
    local screen_nvim = n.new_session(false, { args = argv, merge = false })
    set_session(screen_nvim)
    local screen = Screen.new(70, 10)
    screen:set_default_attr_ids({
      [1] = { foreground = Screen.colors.NvimDarkGrey4 },
      [2] = { background = Screen.colors.NvimDarkGrey1, foreground = Screen.colors.NvimLightGrey3 },
      [3] = { foreground = Screen.colors.NvimLightCyan },
    })
    return screen
  end

  it('applies ++bad to the incomplete tail of a converted file', function()
    clear()
    local file = fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    for _, case in ipairs({
      { 'cp932', 'ab\130', '\130' },
      { 'utf-16le', 'a\0b\0c', 'c' },
      { 'utf-8', 'ab\195', '\195' },
    }) do
      local f = assert(io.open(file, 'wb'))
      f:write(case[2])
      f:close()
      for _, policy in ipairs({ { '_', '_' }, { 'drop', '' }, { 'keep', case[3] } }) do
        command(('edit! ++enc=%s ++bad=%s %s'):format(case[1], policy[1], fn.fnameescape(file)))
        eq({ 'ab' .. policy[2] }, api.nvim_buf_get_lines(0, 0, -1, false))
        eq(case[1], api.nvim_get_option_value('fileencoding', { buf = 0 }))
        eq(
          case[1] ~= 'utf-8' or policy[1] ~= 'keep',
          api.nvim_get_option_value('readonly', { buf = 0 })
        )
      end
    end
    eq(0, fn.writefile({ 'ab\130' }, file, 'b'))
    command('set fileencodings=cp932,latin1')
    command('edit! ' .. fn.fnameescape(file))
    eq('latin1', api.nvim_get_option_value('fileencoding', { buf = 0 }))
    eq({ 'ab' .. fn.nr2char(0x82) }, api.nvim_buf_get_lines(0, 0, -1, false))
  end)

  it('keeps the final decoded character of a CP1255 file', function()
    clear()
    local file = fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    command('set nobackup backupskip=')
    for _, backup in ipairs({ 'nowritebackup', 'writebackup' }) do
      command('set ' .. backup)
      for _, eol in ipairs({ false, true }) do
        local bytes = eol and { '\224', '' } or { '\224' }
        eq(0, fn.writefile(bytes, file, 'b'))
        command('edit! ++enc=cp1255 ' .. fn.fnameescape(file))
        eq('cp1255', api.nvim_get_option_value('fileencoding', { buf = 0 }))
        eq({ fn.nr2char(0x5d0) }, api.nvim_buf_get_lines(0, 0, -1, false))
        eq(eol, api.nvim_get_option_value('endofline', { buf = 0 }))
        command('setlocal nofixeol')
        command('write')
        eq(bytes, fn.readfile(file, 'b'))
      end
    end
  end)

  it('writes Latin-1 ASCII runs around split characters and embedded NULs', function()
    clear()
    local file = fn.tempname()
    t.finally(function()
      os.remove(file)
      os.remove(file .. '~')
    end)
    local prefix = string.rep('x', 8191)
    local cases = {
      { { 'ASCII\0text', 'next' }, { 'ASCII\0text', 'next' } },
      {
        { prefix .. fn.nr2char(0xe9) .. 'tail\0text', 'next' .. fn.nr2char(0xff) },
        { prefix .. '\233tail\0text', 'next\255' },
      },
    }
    command('set nobackup nofsync backupskip=')
    for _, case in ipairs(cases) do
      api.nvim_buf_set_lines(0, 0, -1, false, case[1])
      for _, backup in ipairs({ 'nowritebackup', 'writebackup' }) do
        command('set ' .. backup)
        for _, format in ipairs({ { 'unix', '\n' }, { 'dos', '\r\n' }, { 'mac', '\r' } }) do
          command(('setlocal fileformat=%s fileencoding=latin1'):format(format[1]))
          command('write! ' .. fn.fnameescape(file))
          eq(table.concat(case[2], format[2]) .. format[2], read_file(file))
        end
      end
    end
  end)

  it('finishes UTF-7 on each write pass, not between chunks', function()
    clear()
    local file = fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    local prefix = string.rep('x', 8191)
    local bytes = { prefix .. '+AKM-' }
    -- Read only ASCII: macOS libiconv decodes a final "+AKM-" as "£-".
    eq(0, fn.writefile({ prefix }, file, 'b'))
    command('set nobackup backupskip=')
    command('edit ++enc=utf-7 ' .. fn.fnameescape(file))
    eq('utf-7', api.nvim_get_option_value('fileencoding', { buf = 0 }))
    api.nvim_buf_set_lines(0, 0, -1, false, { prefix .. fn.nr2char(0xa3) })
    command('setlocal nofixeol')
    for _, backup in ipairs({ 'nowritebackup', 'writebackup' }) do
      command('set ' .. backup)
      command('write')
      eq(bytes, fn.readfile(file, 'b'))
    end
    command('set nowritebackup')
    api.nvim_buf_set_lines(0, 0, -1, false, { prefix .. '\195' })
    matches('E513:', pcall_err(command, 'write'))
    eq(bytes, fn.readfile(file, 'b'))
  end)

  it("fsync() with 'nofsync' #8304", function()
    clear({ args = { '--cmd', 'set nofsync directory=Xtest_startup_swapdir' } })

    -- These cases ALWAYS force fsync (regardless of 'fsync' option):

    -- 1. Idle (CursorHold) with modified buffers (+ 'swapfile').
    command('write Xtest_startup_file1')
    feed('Afoo<esc>h')
    command('write')
    eq(0, request('nvim__stats').fsync)
    command('set swapfile')
    command('set updatetime=1')
    feed('Azub<esc>h') -- File is 'modified'.
    sleep(3) -- Allow 'updatetime' to expire.
    retry(3, nil, function()
      eq(1, request('nvim__stats').fsync)
    end)
    command('set updatetime=100000 updatecount=100000')

    -- 2. Explicit :preserve command.
    command('preserve')
    -- TODO: should be exactly 2; where is the extra fsync() is coming from? #26404
    ok(request('nvim__stats').fsync == 2 or request('nvim__stats').fsync == 3)

    -- 3. Enable 'fsync' option, write file.
    command('set fsync')
    feed('Abaz<esc>h')
    command('write')
    -- TODO: should be exactly 4; where is the extra fsync() is coming from? #26404
    ok(request('nvim__stats').fsync == 4 or request('nvim__stats').fsync == 5)
    eq('foozubbaz', trim(read_file('Xtest_startup_file1')))

    -- 4. Exit caused by deadly signal (+ 'swapfile').
    local j =
      fn.jobstart(vim.iter({ nvim_prog, args, '--embed' }):flatten():totable(), { rpc = true })
    fn.rpcrequest(
      j,
      'nvim_exec2',
      [[
      set nofsync directory=Xtest_startup_swapdir
      edit Xtest_startup_file2
      write
      put ='fsyncd text'
    ]],
      {}
    )
    eq('Xtest_startup_swapdir', fn.rpcrequest(j, 'nvim_eval', '&directory'))
    fn.jobstop(j) -- Send deadly signal.

    local screen = startup()
    feed(':recover Xtest_startup_file2<cr>')
    screen:expect({ any = [[Using swap file "Xtest_startup_swapdir[/\]Xtest_startup_file2%.swp"]] })
    feed('<cr>')
    screen:expect({ any = 'fsyncd text' })

    -- 5. SIGPWR signal.
    -- oldtest: Test_signal_PWR()
  end)

  it('backup #9709', function()
    clear({
      args = {
        '-i',
        'Xtest_startup_shada',
        '--cmd',
        'set directory=Xtest_startup_swapdir',
      },
    })

    command('write Xtest_startup_file1')
    feed('ifoo<esc>')
    command('set backup')
    command('set backupcopy=yes')
    command('write')
    feed('Abar<esc>')
    command('write')

    local foobar_contents = trim(read_file('Xtest_startup_file1'))
    local bar_contents = trim(read_file('Xtest_startup_file1~'))

    eq('foobar', foobar_contents)
    eq('foo', bar_contents)
  end)

  it('backup with full path #11214', function()
    clear()
    mkdir('Xtest_backupdir')
    command('set backup')
    command('set backupdir=Xtest_backupdir//')
    command('write Xtest_startup_file1')
    feed('ifoo<esc>')
    command('write')
    feed('Abar<esc>')
    command('write')

    -- Backup filename = fullpath, separators replaced with "%".
    local backup_file_name = string.gsub(
      currentdir() .. '/Xtest_startup_file1',
      is_os('win') and '[:/\\]' or '/',
      '%%'
    ) .. '~'
    local foo_contents = trim(read_file('Xtest_backupdir/' .. backup_file_name))
    local foobar_contents = trim(read_file('Xtest_startup_file1'))

    eq('foobar', foobar_contents)
    eq('foo', foo_contents)
  end)

  it('backup with full path with spaces', function()
    clear()
    mkdir('Xtest_backupdir with spaces')
    command('set backup')
    command('set backupdir=Xtest_backupdir\\ with\\ spaces//')
    command('write Xtest_startup_file1')
    feed('ifoo<esc>')
    command('write')
    feed('Abar<esc>')
    command('write')

    -- Backup filename = fullpath, separators replaced with "%".
    local backup_file_name = string.gsub(
      currentdir() .. '/Xtest_startup_file1',
      is_os('win') and '[:/\\]' or '/',
      '%%'
    ) .. '~'
    local foo_contents = trim(read_file('Xtest_backupdir with spaces/' .. backup_file_name))
    local foobar_contents = trim(read_file('Xtest_startup_file1'))

    eq('foobar', foobar_contents)
    eq('foo', foo_contents)
  end)

  it('backup symlinked files #11349', function()
    clear()

    local initial_content = 'foo'
    local link_file_name = 'Xtest_startup_file2'
    local backup_file_name = link_file_name .. '~'

    write_file('Xtest_startup_file1', initial_content, false)
    uv.fs_symlink('Xtest_startup_file1', link_file_name)
    command('set backup')
    command('set backupcopy=yes')
    command('edit ' .. link_file_name)
    feed('Abar<esc>')
    command('write')

    local backup_raw = read_file(backup_file_name)
    neq(nil, backup_raw, 'Expected backup file ' .. backup_file_name .. 'to exist but did not')
    eq(initial_content, trim(backup_raw), 'Expected backup to contain original contents')
  end)

  it('backup symlinked files in first available backupdir #11349', function()
    clear()

    local initial_content = 'foo'
    local backup_dir = 'Xtest_backupdir'
    local link_file_name = 'Xtest_startup_file2'
    local backup_file_name = vim.fs.joinpath(backup_dir, link_file_name .. '~')

    write_file('Xtest_startup_file1', initial_content, false)
    uv.fs_symlink('Xtest_startup_file1', link_file_name)
    mkdir(backup_dir)
    command('set backup')
    command('set backupcopy=yes')
    command('set backupdir=.__this_does_not_exist__,' .. backup_dir)
    command('edit ' .. link_file_name)
    feed('Abar<esc>')
    command('write')

    local backup_raw = read_file(backup_file_name)
    neq(nil, backup_raw, 'Expected backup file ' .. backup_file_name .. ' to exist but did not')
    eq(initial_content, trim(backup_raw), 'Expected backup to contain original contents')
  end)

  it('readfile() on multibyte filename #10586', function()
    clear()
    local text = {
      'line1',
      '  ...line2...  ',
      '',
      'line3!',
      'тест yay тест.',
      '',
    }
    local fname = 'Xtest_тест.md'
    fn.writefile(text, fname, 's')
    table.insert(text, '')
    eq(text, fn.readfile(fname, 'b'))
  end)
  it('reads lines spanning input chunks', function()
    clear()
    local lines = { 'prefix', string.rep('x', 0x10000 + 17), 'suffix' }
    fn.writefile(lines, 'Xtest_fileio_chunks')
    command('edit Xtest_fileio_chunks')
    eq(lines, api.nvim_buf_get_lines(0, 0, -1, true))
  end)

  it('edits, yanks and undoes lines sharing a read block', function()
    clear()
    local lines = {
      'first line from the input block',
      'second line from the input block',
      'third line from the input block',
    }
    fn.writefile(lines, 'Xtest_fileio_chunks')
    command('edit Xtest_fileio_chunks')

    feed('gg2yyGp')
    local pasted = { lines[1], lines[2], lines[3], lines[1], lines[2] }
    eq(pasted, api.nvim_buf_get_lines(0, 0, -1, true))
    feed('gg0rF')
    eq('First line from the input block', api.nvim_buf_get_lines(0, 0, 1, true)[1])
    eq({ lines[1], lines[2] }, fn.getreg('"', 1, true))
    feed('u')
    eq(pasted, api.nvim_buf_get_lines(0, 0, -1, true))
    feed('u')
    eq(lines, api.nvim_buf_get_lines(0, 0, -1, true))
    feed('<C-r>')
    eq(pasted, api.nvim_buf_get_lines(0, 0, -1, true))
  end)

  it('reads a line longer than one read() chunk', function()
    clear()
    local long = ('0123456789'):rep(300000)
    write_file('Xtest-long-line', 'first\r\n' .. long .. '\r\nlast\r\n')
    command('edit Xtest-long-line')
    eq({ 'first', long, 'last' }, api.nvim_buf_get_lines(0, 0, -1, true))
    eq('dos', api.nvim_get_option_value('fileformat', {}))
    command('edit! ++enc=latin1 Xtest-long-line')
    eq({ 'first', long, 'last' }, api.nvim_buf_get_lines(0, 0, -1, true))
  end)

  it("read invalid u8 over INT_MAX doesn't segfault", function()
    clear()
    command('call writefile(0zFFFFFFFF, "Xtest-u8-int-max")')
    -- This should not segfault
    command('edit ++enc=utf32 Xtest-u8-int-max')
    assert_alive()
  end)

  it('rename() replaces an existing file with a directory', function()
    clear()
    mkdir('Xtest_rename_dir')
    write_file('Xtest_rename_dir/file', 'dir_content')
    write_file('Xtest_rename_dest', 'old_content')

    eq(0, fn.rename('Xtest_rename_dir', 'Xtest_rename_dest'))
    eq(nil, uv.fs_stat('Xtest_rename_dir'))
    eq('directory', uv.fs_stat('Xtest_rename_dest').type)
    eq('dir_content', read_file('Xtest_rename_dest/file'))
  end)

  it(':w! does not show "file has been changed" warning', function()
    clear()
    write_file('Xtest-overwrite-forced', 'foobar')
    command('set nofixendofline')
    local screen = Screen.new(40, 4)
    command('set shortmess-=F')

    command('e Xtest-overwrite-forced')
    screen:expect([[
      ^foobar                                  |
      {1:~                                       }|*2
      "Xtest-overwrite-forced" [noeol] 1L, 6B |
    ]])

    -- Get current unix time.
    local cur_unix_time = os.time(os.date('!*t'))
    local future_time = cur_unix_time + 999999
    -- Set the file's access/update time to be
    -- greater than the time at which it was created.
    uv.fs_utime('Xtest-overwrite-forced', future_time, future_time)
    -- use async feed_command because nvim basically hangs on the prompt
    feed_command('w')
    screen:expect([[
      {9:WARNING: The file has been changed since}|
      {9: reading it!!!}                          |
      {6:Do you really want to write to it (y/n)?}|
      ^                                        |
    ]])

    feed('n')
    feed('<cr>')
    screen:expect([[
      ^foobar                                  |
      {1:~                                       }|*2
                                              |
    ]])
    -- Use a screen test because the warning does not set v:errmsg.
    command('w!')
    screen:expect([[
      ^foobar                                  |
      {1:~                                       }|*2
      <erwrite-forced" [noeol] 1L, 6B written |
    ]])
  end)

  --- Edits Xtest-reload with `text`, dated so that :checktime reloads it after the next write.
  local function edit_reload_file(text)
    clear()
    write_file('Xtest-reload', text)
    local mtime = os.time() - 10
    uv.fs_utime('Xtest-reload', mtime, mtime)
    command('edit Xtest-reload')
  end

  for _, event in ipairs({ 'BufReadPre', 'BufReadPost' }) do
    it('keeps the old text when ' .. event .. ' fails during a reload', function()
      edit_reload_file('one\ntwo\n')
      command('autocmd ' .. event .. ' Xtest-reload throw "boom"')
      write_file('Xtest-reload', 'new\n')
      matches('boom', pcall_err(command, 'checktime'))
      eq({ 'one', 'two' }, api.nvim_buf_get_lines(0, 0, -1, true))
      eq(false, api.nvim_get_option_value('modified', {}))
    end)
  end

  it('replaces a buffer whose only line is empty on reload', function()
    edit_reload_file('\n')
    write_file('Xtest-reload', 'new\ntext\n')
    command('checktime')
    eq({ 'new', 'text' }, api.nvim_buf_get_lines(0, 0, -1, true))
    eq(false, api.nvim_get_option_value('modified', {}))
    command('undo')
    eq({ '' }, api.nvim_buf_get_lines(0, 0, -1, true))
    command('write')
    eq('\n', read_file('Xtest-reload'))
  end)

  it('keeps a buffer whose only line is empty when a reload fails', function()
    edit_reload_file('\n')
    command('autocmd BufReadPost Xtest-reload throw "boom"')
    write_file('Xtest-reload', 'new\n')
    matches('boom', pcall_err(command, 'checktime'))
    eq({ '' }, api.nvim_buf_get_lines(0, 0, -1, true))
    eq(false, api.nvim_get_option_value('modified', {}))
    command('write!')
    eq('\n', read_file('Xtest-reload'))
  end)
end)

describe('tmpdir', function()
  local tmproot_pat = [=[.*[/\\]nvim%.[^/\\]+]=]
  local testlog = 'Xtest_tmpdir_log'
  local os_tmpdir ---@type string

  before_each(function()
    -- Fake /tmp dir so that we can mess it up.
    os_tmpdir = assert(vim.uv.fs_mkdtemp(vim.fs.dirname(t.tmpname(false)) .. '/nvim_XXXXXXXXXX'))
  end)

  after_each(function()
    check_close()
    os.remove(testlog)
  end)

  local function get_tmproot()
    -- Tempfiles typically look like: "…/nvim.<user>/xxx/0".
    --  - "…/nvim.<user>/xxx/" is the per-process tmpdir, not shared with other Nvims.
    --  - "…/nvim.<user>/" is the tmpdir root, shared by all Nvims (normally).
    local tmproot = (fn.tempname()):match(tmproot_pat)
    ok(tmproot:len() > 4, 'tmproot like "nvim.foo"', tmproot)
    return tmproot
  end

  local function clear_with_tmpdir(dir)
    -- The test-ID socket might not fit under this TMPDIR. These tests use stdio.
    clear({ args_rm = { '--listen' }, env = { NVIM_LOG_FILE = testlog, TMPDIR = dir } })
  end

  it('failure modes', function()
    clear_with_tmpdir(os_tmpdir)
    assert_nolog('tempdir is not a directory', testlog)
    assert_nolog('tempdir has invalid permissions', testlog)

    local tmproot = get_tmproot()

    -- Test how Nvim handles invalid tmpdir root (by hostile users or accidents).
    --
    -- "…/nvim.<user>/" is not a directory:
    expect_exit(command, ':qall!')
    rmdir(tmproot)
    write_file(tmproot, '') -- Not a directory, vim_mktempdir() should skip it.
    clear_with_tmpdir(os_tmpdir)
    matches(tmproot_pat, fn.stdpath('run')) -- Tickle vim_mktempdir().
    -- Assert that broken tmpdir root was handled.
    assert_log('tempdir root not a directory', testlog, 100)

    -- "…/nvim.<user>/" has wrong permissions:
    skip(is_os('win'), 'TODO(justinmk): need setfperm/getfperm on Windows. #8244')
    os.remove(testlog)
    os.remove(tmproot)
    mkdir(tmproot)
    fn.setfperm(tmproot, 'rwxr--r--') -- Invalid permissions, vim_mktempdir() should skip it.
    clear_with_tmpdir(os_tmpdir)
    matches(tmproot_pat, fn.stdpath('run')) -- Tickle vim_mktempdir().
    -- Assert that broken tmpdir root was handled.
    assert_log('tempdir root has invalid permissions', testlog, 100)
  end)

  it('too long', function()
    local bigname = ('%s/%s'):format(os_tmpdir, ('x'):rep(666))
    mkdir(bigname)
    clear_with_tmpdir(bigname)
    matches(tmproot_pat, fn.stdpath('run')) -- Tickle vim_mktempdir().
    local len = (fn.tempname()):len()
    ok(len > 4 and len < 256, '4 < len < 256', tostring(len))
  end)

  it('disappeared #1432', function()
    clear_with_tmpdir(os_tmpdir)
    assert_nolog('tempdir disappeared', testlog)

    local function rm_tmpdir()
      local tmpname1 = fn.tempname()
      local tmpdir1 = fn.fnamemodify(tmpname1, ':h')
      eq(fn.stdpath('run'), tmpdir1)

      rmdir(tmpdir1)
      retry(nil, 1000, function()
        eq(0, fn.isdirectory(tmpdir1))
      end)
      local tmpname2 = fn.tempname()
      local tmpdir2 = fn.fnamemodify(tmpname2, ':h')
      neq(tmpdir1, tmpdir2)
    end

    -- Your antivirus hates you...
    rm_tmpdir()
    assert_log('tempdir disappeared', testlog, 100)
    fn.tempname()
    fn.tempname()
    fn.tempname()
    eq('', api.nvim_get_vvar('errmsg'))
    rm_tmpdir()
    fn.tempname()
    fn.tempname()
    fn.tempname()
    eq('E5431: tempdir disappeared (2 times)', api.nvim_get_vvar('errmsg'))
    rm_tmpdir()
    eq('E5431: tempdir disappeared (3 times)', api.nvim_get_vvar('errmsg'))
  end)
end)
