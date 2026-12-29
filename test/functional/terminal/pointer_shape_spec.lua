local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')
local tt = require('test.functional.testterm')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq, exec_lua = n.api, t.eq, n.exec_lua
local OSC = '\027]22;'
local ST = '\027\\'

local function shapes(output)
  local result = {}
  for shape in output:gmatch('\027%]22;([%w%-]*)[\027\007]') do
    result[#result + 1] = shape
  end
  return result
end

describe(':terminal OSC 22 pointer shape', function()
  local screen, sent

  local function capture()
    sent = {}
    screen._osc22_flushes = 0
    function screen:_handle_ui_send(content)
      sent[#sent + 1] = content
    end
    function screen:_handle_flush()
      self._osc22_flushes = self._osc22_flushes + 1
    end
  end

  before_each(function()
    n.clear()
    n.command('set laststatus=0 noshowmode')
    screen = Screen.new(40, 8, { stdout_tty = true })
    capture()
  end)

  local function expect(expected)
    -- Require a fresh redraw even for negative assertions, rather than passing
    -- before the UI has received a pending mode/shape change.
    local flushes = screen._osc22_flushes
    n.command('redraw!')
    screen:expect(function()
      eq(true, screen._osc22_flushes > flushes)
      eq(expected, shapes(table.concat(sent)))
    end)
  end

  it('forwards the requested shape only in Terminal mode', function()
    local chan = api.nvim_open_term(0, {})
    api.nvim_chan_send(chan, OSC .. 'pointer\007')
    expect({})
    n.feed('i')
    expect({ 'pointer' })
    api.nvim_chan_send(chan, OSC .. 'crosshair' .. ST)
    expect({ 'pointer', 'crosshair' })
    n.feed('<C-\\><C-N>')
    expect({ 'pointer', 'crosshair', '' })
    n.feed('i')
    expect({ 'pointer', 'crosshair', '', 'crosshair' })
  end)

  it('keeps defaults untouched and ignores invalid, incomplete and cancelled requests', function()
    local chan = api.nvim_open_term(0, {})
    n.feed('i')
    api.nvim_chan_send(chan, 'ordinary output' .. OSC .. 'invalid-name\007')
    expect({})
    api.nvim_chan_send(chan, OSC .. 'pointer')
    expect({})
    api.nvim_chan_send(chan, '\030') -- CAN
    expect({})
    api.nvim_chan_send(chan, OSC .. 'pointer\007')
    expect({ 'pointer' })
    api.nvim_chan_send(chan, OSC .. 'invalid-name' .. ST)
    api.nvim_chan_send(chan, OSC .. 'pointer\007ordinary output')
    expect({ 'pointer' })
  end)

  it('accepts split requests, text, reset and Ghostty aliases', function()
    local chan = api.nvim_open_term(0, {})
    n.feed('i')
    for _, byte in ipairs({ '\027', ']', '22;', 'text', '\027', '\\' }) do
      api.nvim_chan_send(chan, byte)
    end
    expect({ 'text' })
    api.nvim_chan_send(chan, OSC .. 'hand\007')
    expect({ 'text', 'pointer' })
    api.nvim_chan_send(chan, OSC .. ST)
    expect({ 'text', 'pointer', 'text' })
    api.nvim_chan_send(chan, OSC .. 'default' .. ST)
    expect({ 'text', 'pointer', 'text', 'default' })
    -- Native libghostty preserves the requested mouse shape across RIS.
    api.nvim_chan_send(chan, '\027c')
    expect({ 'text', 'pointer', 'text', 'default' })
  end)

  it('isolates background buffers and restores after switching windows', function()
    local first = api.nvim_get_current_buf()
    local chan = api.nvim_open_term(first, {})
    local second = api.nvim_create_buf(true, false)
    local other = api.nvim_open_term(second, {})
    api.nvim_chan_send(chan, OSC .. 'pointer\007')
    api.nvim_chan_send(other, OSC .. 'wait\007')
    n.feed('i')
    expect({ 'pointer' })
    api.nvim_chan_send(other, OSC .. 'crosshair\007')
    expect({ 'pointer' })
    n.feed('<C-\\><C-N>')
    n.command('vsplit')
    api.nvim_set_current_buf(second)
    n.feed('i')
    expect({ 'pointer', '', 'crosshair' })
    n.feed('<C-\\><C-N>')
    expect({ 'pointer', '', 'crosshair', '' })
    n.feed('<C-W>w')
    n.feed('i')
    expect({ 'pointer', '', 'crosshair', '', 'pointer' })
    n.feed('<C-\\><C-N>')
    expect({ 'pointer', '', 'crosshair', '', 'pointer', '' })
    api.nvim_buf_delete(first, { force = true })
    expect({ 'pointer', '', 'crosshair', '', 'pointer', '' })
  end)

  it('resets when the focused terminal closes', function()
    local chan = api.nvim_open_term(0, {})
    api.nvim_chan_send(chan, OSC .. 'pointer\007')
    n.feed('i')
    expect({ 'pointer' })
    n.fn.chanclose(chan)
    expect({ 'pointer', '' })
  end)

  it('initializes a newly attached TTY UI without sending escapes to a non-TTY UI', function()
    local chan = api.nvim_open_term(0, {})
    api.nvim_chan_send(chan, OSC .. 'pointer\007')
    n.feed('i')
    expect({ 'pointer' })
    screen:detach()
    screen:attach()
    expect({ 'pointer', 'pointer' })
    screen:detach()
    screen = Screen.new(40, 8)
    capture()
    api.nvim_chan_send(chan, OSC .. 'wait\007')
    expect({})
  end)
end)

describe('OSC 22 real TUI', function()
  it('forwards pointer shapes to the host and resets on exit', function()
    n.clear()
    exec_lua([[
      _G.osc22_output = ''
      function _G.Osc22Output(_, data)
        _G.osc22_output = _G.osc22_output .. table.concat(data, '\n')
      end
    ]])
    local address = n.new_pipename()
    tt.setup_child_nvim({ '--listen', address, '-u', 'NONE', '-i', 'NONE' }, {
      job_opts = { on_stdout = 'v:lua.Osc22Output' },
    })
    local child
    t.retry(nil, 3000, function()
      child = n.connect(address)
    end)
    t.finally(function()
      child:close()
    end)
    local run = tt.make_lua_executor(child)
    run([[
      local chan = vim.api.nvim_open_term(0, {})
      vim.api.nvim_chan_send(chan, '\027]22;pointer\007')
      vim.cmd.startinsert()
    ]])
    t.retry(nil, 3000, function()
      eq({ 'pointer' }, shapes(exec_lua('return _G.osc22_output')))
    end)
    child:notify('nvim_command', 'qall!')
    tt.expect_exitcode(0)
    eq({ 'pointer', '' }, shapes(exec_lua('return _G.osc22_output')))
  end)
end)
