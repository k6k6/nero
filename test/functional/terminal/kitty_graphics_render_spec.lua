local t = require('test.testutil')
local n = require('test.functional.testnvim')()

local describe, it, before_each, finally = t.describe, t.it, t.before_each, t.finally
local api, clear, eq, exec_lua, fn, retry = n.api, n.clear, t.eq, n.exec_lua, n.fn, t.retry

--- 4x4 PNG image bytes.
---@type string
-- stylua: ignore
local PNG_4X4 = string.char(unpack({
  137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4, 0,
  0, 0, 4, 8, 6, 0, 0, 0, 169, 241, 158, 126, 0, 0, 0, 1, 115, 82, 71, 66, 0,
  174, 206, 28, 233, 0, 0, 0, 39, 73, 68, 65, 84, 8, 153, 99, 252, 207, 192,
  240, 159, 129, 129, 129, 193, 226, 63, 3, 3, 3, 3, 3, 3, 19, 3, 26, 96, 97,
  156, 1, 145, 250, 207, 184, 12, 187, 10, 0, 36, 189, 6, 125, 75, 9, 40, 46,
  0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
}))

local PLACEHOLDER = '\244\142\187\174' -- U+10EEEE

local function attach_kitty_ui()
  local pipe = n.new_pipename()
  fn.serverstart(pipe)
  local ui_sess = n.connect(pipe)
  finally(function()
    pcall(function()
      ui_sess:close()
    end)
  end)

  local state = {
    ui_send = {},
    hl_attrs = {},
    grid = {},
  }

  local function handle_redraw(events)
    for _, ev in ipairs(events) do
      local name = ev[1]
      if name == 'ui_send' then
        for i = 2, #ev do
          table.insert(state.ui_send, ev[i][1])
        end
      elseif name == 'hl_attr_define' then
        for i = 2, #ev do
          state.hl_attrs[ev[i][1]] = ev[i][2]
        end
      elseif name == 'grid_resize' then
        for i = 2, #ev do
          local _, w, h = ev[i][1], ev[i][2], ev[i][3]
          state.grid = {}
          for r = 0, h - 1 do
            state.grid[r] = {}
            for c = 0, w - 1 do
              state.grid[r][c] = { text = ' ', hl_id = 0 }
            end
          end
        end
      elseif name == 'grid_line' then
        for i = 2, #ev do
          local _, row, col_start, cells = ev[i][1], ev[i][2], ev[i][3], ev[i][4]
          if state.grid[row] then
            local col = col_start
            local hl_id = 0
            for _, cell in ipairs(cells) do
              local text = cell[1]
              if cell[2] ~= nil then
                hl_id = cell[2]
              end
              local rep = cell[3] or 1
              for _ = 1, rep do
                if state.grid[row][col] then
                  state.grid[row][col] = { text = text, hl_id = hl_id }
                end
                col = col + 1
              end
            end
          end
        end
      end
    end
  end

  local function pump()
    ui_sess:notify('nvim_eval', '1')
    for _ = 1, 32 do
      local msg = ui_sess:next_message(20)
      if not msg then
        break
      end
      if msg[1] == 'notification' and msg[2] == 'redraw' then
        handle_redraw(msg[3])
      end
    end
  end

  ui_sess:request('nvim_ui_attach', 40, 12, { ext_linegrid = true, rgb = true, stdout_tty = true })
  ui_sess:request('nvim_ui_term_event', '_nero_cell_size', { 10, 20 })
  ui_sess:request('nvim_ui_term_event', '_nero_kitty_graphics', { true, true })
  pump()

  return ui_sess, state, pump
end

describe('kitty graphics U=1 rendering', function()
  before_each(clear)

  it('forwards PNG images as U=1 virtual placements without mutating buffer text', function()
    local ui_sess, state, pump = attach_kitty_ui()

    local info = exec_lua('return require("nero").info()')
    eq(true, info.image_rendering)
    api.nvim_command('checkhealth nero')
    t.matches('Image rendering in Nero: available', n.curbuf_contents())

    api.nvim_command('enew!')
    local buf = api.nvim_get_current_buf()
    local term = exec_lua(function()
      _G.input_data = ''
      return vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.input_data = _G.input_data .. data
        end,
      })
    end)

    -- Support query is answered with OK when a capable host UI is attached.
    api.nvim_chan_send(term, '\027_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\027\\')
    eq('\027_Gi=31;OK\027\\', exec_lua('return _G.input_data'))

    -- Transmit and display a 4x4 PNG covering 4x2 cells.
    exec_lua('_G.input_data = ""')
    local b64 = exec_lua('return vim.base64.encode(...)', PNG_4X4)
    api.nvim_chan_send(term, string.format('\027_Gf=100,a=T,t=d,i=7,c=4,r=2;%s\027\\', b64))
    eq('\027_Gi=7;OK\027\\', exec_lua('return _G.input_data'))

    local host_id
    retry(nil, 2000, function()
      pump()
      local joined = table.concat(state.ui_send)
      local id = joined:match('\027_Gf=100,a=t,t=d,i=(%d+),q=2,m=0;')
      t.ok(id ~= nil, 'transmit APC', joined)
      host_id = tonumber(id)
      t.matches(string.format('\027_Ga=p,U=1,i=%d,c=4,r=2,q=2\027\\', host_id), joined)
    end)

    -- Verify screen grid contains U+10EEEE placeholders with exact 24-bit fg ID.
    local expected_fg = bit.band(host_id, 0xFFFFFF)
    retry(nil, 2000, function()
      pump()
      for r = 0, 1 do
        for c = 0, 3 do
          local cell = state.grid[r] and state.grid[r][c]
          t.ok(cell ~= nil, 'grid cell', tostring(r) .. ',' .. tostring(c))
          t.ok(
            cell.text:sub(1, #PLACEHOLDER) == PLACEHOLDER,
            'placeholder glyph at ' .. r .. ',' .. c,
            cell.text
          )
          local attr = state.hl_attrs[cell.hl_id]
          t.ok(attr ~= nil, 'hl attr for placeholder', tostring(cell.hl_id))
          eq(expected_fg, attr.foreground)
        end
      end
    end)

    -- Buffer text must never contain U+10EEEE placeholder glyphs.
    local buf_text = table.concat(api.nvim_buf_get_lines(buf, 0, -1, false), '\n')
    eq(nil, buf_text:find(PLACEHOLDER, 1, true))

    -- Floating window occludes only overlapping cells.
    local fbuf = api.nvim_create_buf(false, true)
    api.nvim_buf_set_lines(fbuf, 0, -1, false, { 'XX' })
    local fwin = api.nvim_open_win(fbuf, false, {
      relative = 'editor',
      row = 0,
      col = 1,
      width = 2,
      height = 1,
      style = 'minimal',
    })
    retry(nil, 2000, function()
      pump()
      eq('X', state.grid[0][1].text)
      eq('X', state.grid[0][2].text)
      eq(PLACEHOLDER, state.grid[0][0].text:sub(1, #PLACEHOLDER))
      eq(PLACEHOLDER, state.grid[0][3].text:sub(1, #PLACEHOLDER))
    end)
    api.nvim_win_close(fwin, true)

    -- Deleting the inner image sends delete APC and removes placeholders.
    state.ui_send = {}
    api.nvim_chan_send(term, '\027_Ga=d,d=i,i=7\027\\')
    retry(nil, 2000, function()
      pump()
      local joined = table.concat(state.ui_send)
      t.matches(string.format('\027_Ga=d,d=I,i=%d,q=2\027\\', host_id), joined)
      eq(nil, state.grid[0][0].text:find(PLACEHOLDER, 1, true))
    end)

    -- Re-upload image, then disable rgb and verify cleanup + disabled state.
    state.ui_send = {}
    api.nvim_chan_send(term, string.format('\027_Gf=100,a=T,t=d,i=9,c=2,r=1;%s\027\\', b64))
    local host_id_2
    retry(nil, 2000, function()
      pump()
      local id = table.concat(state.ui_send):match('\027_Gf=100,a=t,t=d,i=(%d+),q=2,m=0;')
      t.ok(id ~= nil, 'second transmit APC', table.concat(state.ui_send))
      host_id_2 = tonumber(id)
    end)

    state.ui_send = {}
    ui_sess:request('nvim_ui_set_option', 'rgb', false)
    retry(nil, 2000, function()
      pump()
      local joined = table.concat(state.ui_send)
      t.matches(string.format('\027_Ga=d,d=I,i=%d,q=2\027\\', host_id_2), joined)
    end)
    eq(false, exec_lua('return require("nero").info().image_rendering'))

    -- Support queries stop replying once rgb is disabled.
    exec_lua('_G.input_data = ""')
    api.nvim_chan_send(term, '\027_Gi=32,s=1,v=1,a=q,t=d,f=24;AAAA\027\\')
    eq('', exec_lua('return _G.input_data'))
  end)

  it('displays images that scrolled into scrollback history', function()
    local _, state, pump = attach_kitty_ui()

    api.nvim_command('enew!')
    local term = exec_lua(function()
      _G.input_data = ''
      return vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.input_data = _G.input_data .. data
        end,
      })
    end)

    local b64 = exec_lua('return vim.base64.encode(...)', PNG_4X4)
    api.nvim_chan_send(term, string.format('\027_Gf=100,a=T,t=d,i=11,c=4,r=2;%s\027\\', b64))
    eq('\027_Gi=11;OK\027\\', exec_lua('return _G.input_data'))

    local host_id
    retry(nil, 2000, function()
      pump()
      local id = table.concat(state.ui_send):match('\027_Gf=100,a=t,t=d,i=(%d+),q=2,m=0;')
      t.ok(id ~= nil, 'transmit APC', table.concat(state.ui_send))
      host_id = tonumber(id)
      eq(PLACEHOLDER, state.grid[0][0].text:sub(1, #PLACEHOLDER))
    end)

    -- Scroll the image completely off the active viewport into scrollback.
    state.ui_send = {}
    api.nvim_chan_send(term, string.rep('\r\n', 20))
    n.feed('G')
    retry(nil, 2000, function()
      pump()
      eq(nil, state.grid[0][0].text:find(PLACEHOLDER, 1, true))
      -- Must NOT delete or re-upload the image merely because it scrolled back.
      eq('', table.concat(state.ui_send))
    end)

    -- Scroll back to the top of history in Normal mode: placeholders reappear.
    n.feed('gg')
    local expected_fg = bit.band(host_id, 0xFFFFFF)
    retry(nil, 2000, function()
      pump()
      for r = 0, 1 do
        for c = 0, 3 do
          local cell = state.grid[r] and state.grid[r][c]
          t.ok(cell ~= nil, 'grid cell', tostring(r) .. ',' .. tostring(c))
          t.ok(
            cell.text:sub(1, #PLACEHOLDER) == PLACEHOLDER,
            'scrollback placeholder at ' .. r .. ',' .. c,
            cell.text
          )
          eq(expected_fg, state.hl_attrs[cell.hl_id].foreground)
        end
      end
    end)
  end)

  it('re-uploads active terminal images after vim.ui.img.del(math.huge)', function()
    local _, state, pump = attach_kitty_ui()

    api.nvim_command('enew!')
    local term = exec_lua(function()
      return vim.api.nvim_open_term(0, {})
    end)

    local b64 = exec_lua('return vim.base64.encode(...)', PNG_4X4)
    api.nvim_chan_send(term, string.format('\027_Gf=100,a=T,t=d,i=15,c=3,r=1;%s\027\\', b64))

    local host_id
    retry(nil, 2000, function()
      pump()
      local id = table.concat(state.ui_send):match('\027_Gf=100,a=t,t=d,i=(%d+),q=2,m=0;')
      t.ok(id ~= nil, 'initial transmit APC', table.concat(state.ui_send))
      host_id = tonumber(id)
    end)

    exec_lua(function(png)
      vim.ui.img.set(png, { row = 4, col = 1, width = 2, height = 1 })
    end, PNG_4X4)
    pump()

    state.ui_send = {}
    exec_lua('vim.ui.img.del(math.huge)')

    retry(nil, 2000, function()
      pump()
      local joined = table.concat(state.ui_send)
      local del_start, del_end, del_hdr = joined:find('\027_G([^\027;]+)\027\\')
      t.ok(del_start ~= nil, 'delete all APC', joined)
      t.matches('a=d', del_hdr)
      t.matches('d=A', del_hdr)
      local reupload_pos =
        joined:find(string.format('\027_Gf=100,a=t,t=d,i=%d,q=2,m=0;', host_id), 1, true)
      t.ok(reupload_pos ~= nil, 'reupload APC', joined)
      t.ok(reupload_pos > del_end, 'reupload after delete', joined)
      eq(PLACEHOLDER, state.grid[0][0].text:sub(1, #PLACEHOLDER))
    end)
  end)

  it('advances playing Kitty animations lazily while visible and pauses when hidden', function()
    local _, state, pump = attach_kitty_ui()

    api.nvim_command('enew!')
    local term_buf = api.nvim_get_current_buf()
    local term = exec_lua(function()
      return vim.api.nvim_open_term(0, {})
    end)

    -- 2-frame animation: red 1x1 (30ms) -> blue 1x1 (40ms), looping indefinitely.
    local cmds = '\027_Ga=T,f=32,i=30,s=1,v=1,c=2,r=1;/wAA/w==\027\\'
      .. '\027_Ga=f,f=32,i=30,s=1,v=1,z=40;AAD//w==\027\\'
      .. '\027_Ga=a,i=30,r=1,z=30\027\\'
      .. '\027_Ga=a,i=30,s=3\027\\'
    api.nvim_chan_send(term, cmds)

    local host_id
    local seen_payloads = {}
    local distinct_count = 0
    retry(nil, 2000, function()
      pump()
      local joined = table.concat(state.ui_send)
      for id, payload in joined:gmatch('\027_Gf=100,a=t,t=d,i=(%d+),q=2,m=0;([^\027]+)\027\\') do
        if host_id == nil then
          host_id = tonumber(id)
        else
          eq(host_id, tonumber(id))
        end
        if not seen_payloads[payload] then
          seen_payloads[payload] = true
          distinct_count = distinct_count + 1
        end
      end
      t.ok(distinct_count >= 2, 'at least 2 animation frame payloads', tostring(distinct_count))
    end)

    -- Hide the animated terminal buffer and verify ticks pause while hidden.
    api.nvim_command('enew')
    pump()
    state.ui_send = {}
    exec_lua('vim.wait(120)')
    pump()
    eq('', table.concat(state.ui_send))

    -- Switching back to the terminal buffer resumes animation updates.
    api.nvim_set_current_buf(term_buf)
    retry(nil, 2000, function()
      pump()
      local joined = table.concat(state.ui_send)
      t.matches(string.format('\027_Gf=100,a=t,t=d,i=%d,q=2,m=0;', host_id), joined)
    end)

    -- Stopping playback halts further frame uploads.
    api.nvim_chan_send(term, '\027_Ga=a,i=30,s=1\027\\')
    pump()
    state.ui_send = {}
    exec_lua('vim.wait(120)')
    pump()
    eq('', table.concat(state.ui_send))
  end)

  it(
    'passes through U=1 virtual placements (yazi-style) as a single multi-row host image',
    function()
      local _, state, pump = attach_kitty_ui()

      api.nvim_command('enew!')
      local term = exec_lua(function()
        return vim.api.nvim_open_term(0, {})
      end)

      local row_diacritics = { '\204\133', '\204\141', '\204\142' } -- U+0305, U+030D, U+030E
      local col_diacritics = { '\204\133', '\204\141', '\204\142', '\204\144' } -- U+0305..U+0310
      local b64 = exec_lua('return vim.base64.encode(...)', PNG_4X4)
      local parts = {
        string.format('\027_Gq=2,a=T,C=1,U=1,f=100,i=42,c=4,r=3;%s\027\\', b64),
      }
      for r = 1, 3 do
        parts[#parts + 1] = string.format('\027[%d;1H\027[38;2;0;0;42m', r)
        for c = 1, 4 do
          parts[#parts + 1] = PLACEHOLDER .. row_diacritics[r] .. col_diacritics[c]
        end
      end
      api.nvim_chan_send(term, table.concat(parts))

      local host_id
      retry(nil, 2000, function()
        pump()
        local joined = table.concat(state.ui_send)
        local id = joined:match('\027_Gf=100,a=t,t=d,i=(%d+),q=2,m=0;')
        t.ok(id ~= nil, 'virtual transmit APC', joined)
        host_id = tonumber(id)
        local _, transmit_count = joined:gsub('a=t,t=d', '')
        eq(1, transmit_count)
        t.matches(string.format('\027_Ga=p,U=1,i=%d,c=4,r=3,q=2\027\\', host_id), joined)
      end)

      local expected_fg = bit.band(host_id, 0xFFFFFF)
      retry(nil, 2000, function()
        pump()
        for r = 0, 2 do
          for c = 0, 3 do
            local cell = state.grid[r] and state.grid[r][c]
            t.ok(cell ~= nil, 'grid cell', tostring(r) .. ',' .. tostring(c))
            eq(PLACEHOLDER .. row_diacritics[r + 1], cell.text:sub(1, #PLACEHOLDER + 2))
            eq(expected_fg, state.hl_attrs[cell.hl_id].foreground)
          end
        end
      end)
    end
  )

  it('coalesces yazi kgp-old tiled 1x1 fixed placements into a single host image', function()
    local _, state, pump = attach_kitty_ui()

    api.nvim_command('enew!')
    local term = exec_lua(function()
      return vim.api.nvim_open_term(0, {})
    end)

    local row_diacritics = { '\204\133', '\204\141' } -- U+0305, U+030D
    local b64 = exec_lua('return vim.base64.encode(...)', PNG_4X4)
    local parts = {
      string.format('\027_Gq=2,a=t,i=55,f=100;%s\027\\', b64),
      '\027[1;1H\027_Gq=2,a=p,i=55,p=1,x=0,y=0,w=2,h=2,c=1,r=1,z=-1,C=1\027\\',
      '\027[1;2H\027_Gq=2,a=p,i=55,p=2,x=2,y=0,w=2,h=2,c=1,r=1,z=-1,C=1\027\\',
      '\027[2;1H\027_Gq=2,a=p,i=55,p=3,x=0,y=2,w=2,h=2,c=1,r=1,z=-1,C=1\027\\',
      '\027[2;2H\027_Gq=2,a=p,i=55,p=4,x=2,y=2,w=2,h=2,c=1,r=1,z=-1,C=1\027\\',
    }
    api.nvim_chan_send(term, table.concat(parts))

    local host_id
    retry(nil, 2000, function()
      pump()
      local joined = table.concat(state.ui_send)
      local id = joined:match('\027_Gf=100,a=t,t=d,i=(%d+),q=2,m=0;')
      t.ok(id ~= nil, 'coalesced transmit APC', joined)
      host_id = tonumber(id)
      local _, transmit_count = joined:gsub('a=t,t=d', '')
      eq(1, transmit_count)
      t.matches(string.format('\027_Ga=p,U=1,i=%d,c=2,r=2,q=2\027\\', host_id), joined)
    end)

    local expected_fg = bit.band(host_id, 0xFFFFFF)
    retry(nil, 2000, function()
      pump()
      for r = 0, 1 do
        for c = 0, 1 do
          local cell = state.grid[r] and state.grid[r][c]
          t.ok(cell ~= nil, 'grid cell', tostring(r) .. ',' .. tostring(c))
          eq(PLACEHOLDER .. row_diacritics[r + 1], cell.text:sub(1, #PLACEHOLDER + 2))
          eq(expected_fg, state.hl_attrs[cell.hl_id].foreground)
        end
      end
    end)
  end)
end)
