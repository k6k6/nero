local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq = n.api, t.eq

describe('terminal blank cells and alternate screen compatibility', function()
  local screen, chan
  local rgb = '\027[38;2;18;52;86;48;2;101;67;33m'

  local function open_terminal()
    chan = api.nvim_open_term(0, { force_crlf = false })
    n.feed('i')
  end

  local function send(data)
    api.nvim_chan_send(chan, data)
  end

  local function expect_lines(lines)
    t.retry(nil, nil, function()
      eq(lines, api.nvim_buf_get_lines(0, 0, -1, true))
    end)
  end

  before_each(function()
    n.clear()
    n.command('set laststatus=0 cmdheight=0 noshowmode scrollback=20')
    screen = Screen.new(12, 4)
    screen:set_default_attr_ids({
      [1] = { foreground = 0x123456, background = 0x654321 },
      [2] = {
        foreground = 0x123456,
        background = 0x654321,
        bold = true,
        italic = true,
        underline = true,
      },
      [3] = {
        foreground = 0xe00000,
        background = 0x0000e0,
        fg_indexed = true,
        bg_indexed = true,
      },
      [4] = {
        foreground = 0xe00000,
        background = 0x0000e0,
        fg_indexed = true,
        bg_indexed = true,
        reverse = true,
      },
      [5] = { foreground = 0xabcdef, background = 0x654321 },
    })
  end)

  for _, case in ipairs({
    { name = 'EL', erase = '\027[K', first = '^ABCD{1:        }', tail = '            |*3' },
    { name = 'ECH', erase = '\027[3X', first = '^ABCD{1:   }HIJKL', tail = '            |*3' },
    { name = 'ED', erase = '\027[J', first = '^ABCD{1:        }', tail = '{1:            }|*3' },
  }) do
    it(case.name .. ' retains the erase colors and clears text attributes', function()
      open_terminal()
      send('ABCDEFGHIJKL\027[1;5H' .. rgb .. '\027[1;3;4m' .. case.erase .. '\027[0m\027[H')
      screen:expect(case.first .. '|\n' .. case.tail)
    end)
  end

  it('distinguishes printed spaces from erased cells using the same pen', function()
    open_terminal()
    send(rgb .. '\027[1;3;4m  \027[2X\027[0m\027[1;5HZ\027[H')
    screen:expect([[
      {2:^  }{1:  }Z       |
                  |*3
    ]])
    eq({ '    Z' }, api.nvim_buf_get_lines(0, 0, 1, true))
  end)

  it('preserves indexed erase colors without reverse and honors default colors', function()
    open_terminal()
    send('\027[31;44;7m  \027[2X\027[1;5H\027[39;49m\027[2X\027[0m\027[H')
    screen:expect([[
      {4:^  }{3:  }        |
                  |*3
    ]])
  end)

  it('keeps erased colors after the row enters scrollback', function()
    open_terminal()
    send(rgb .. '\027[2K\027[0m\027[2;1Htwo\r\nthree\r\nfour\r\nfive')
    expect_lines({ '', 'two', 'three', 'four', 'five' })
    n.feed('<C-\\><C-N>gg')
    screen:expect([[
      {1:^            }|
      two         |
      three       |
      four        |
    ]])
  end)

  it('uses configured palette colors for erased cells', function()
    api.nvim_set_var('terminal_color_1', '#123456')
    api.nvim_set_var('terminal_color_4', '#654321')
    open_terminal()
    send('\027[31;44m\027[2K\027[0m')
    screen:expect([[
      {1:^            }|
                  |*3
    ]])
  end)

  it('recolors erased blanks with the same background without changing earlier cells', function()
    open_terminal()
    send(rgb .. '\027[2K\027[0m')
    screen:expect([[
      {1:^            }|
                  |*3
    ]])

    send(rgb .. '\027[38;2;171;205;239m\027[1;5H\027[3X\027[H')
    screen:expect([[
      {1:^    }{5:   }{1:     }|
                  |*3
    ]])
    send('\027[38;2;1;2;3m')
    n.command('redraw!')
    screen:expect_unchanged()
  end)

  it('moves erased colors through character edits and a partial scrolling region', function()
    open_terminal()
    send(
      'TOP\027[4;1HEND\027[2;1H'
        .. rgb
        .. '\027[2K\027[38;2;171;205;239m\027[2;3H\027[2X'
        .. '\027[3;1H\027[2K\027[0m\027[H'
    )
    screen:expect([[
      ^TOP         |
      {1:  }{5:  }{1:        }|
      {5:            }|
      END         |
    ]])

    send('\027[2;3H\027[2@\027[H')
    screen:expect([[
      ^TOP         |
      {1:  }  {5:  }{1:      }|
      {5:            }|
      END         |
    ]])
    send('\027[2;2H\027[3P\027[H')
    screen:expect([[
      ^TOP         |
      {1: }{5:  }{1:      }   |
      {5:            }|
      END         |
    ]])

    send('\027[2;3r\027[S\027[r\027[H')
    screen:expect([[
      ^TOP         |
      {5:            }|
                  |
      END         |
    ]])
    expect_lines({ 'TOP', '', '', 'END' })
  end)

  it(
    'preserves erase colors and the saved pen across fragmented CSI and alternate screens',
    function()
      open_terminal()
      send(rgb .. '\027[2K\027[0m\027[2;1Hprimary\027[H')
      screen:expect([[
      {1:^            }|
      primary     |
                  |*2
    ]])

      send('\027[38;2;171;')
      n.poke_eventloop()
      send('205;239;48;2;101;67;33m')
      send('\027[?1049h\027[H\027[2Jalt\027[0m\027[H')
      screen:expect([[
      {5:^alt         }|
      {5:            }|*3
    ]])

      send('\027[?1049l\027[H')
      screen:expect([[
      {1:^            }|
      primary     |
                  |*2
    ]])
      send('\027[3;1H\027[2')
      n.poke_eventloop()
      send('K\027[H')
      screen:expect([[
      {1:^            }|
      primary     |
      {5:            }|
                  |
    ]])
    end
  )

  it('keeps primary content and saved cursor through alternate screen resize', function()
    open_terminal()
    send('primary\r\nsecond\027[2;3H\027[?1049h\027[Halt\r\nwork')
    expect_lines({ 'alt', 'work', '', '' })

    screen:try_resize(12, 3)
    expect_lines({ 'alt', 'work', '' })
    send('X')
    expect_lines({ 'alt', 'workX', '' })

    screen:try_resize(12, 5)
    expect_lines({ 'alt', 'workX', '', '', '' })
    send('\027[?1049l!')
    expect_lines({ 'primary', 'se!ond', '', '', '' })
  end)

  it('keeps discarded primary history hidden when growing the alternate screen', function()
    screen:try_resize(12, 3)
    n.command('set scrollback=2')
    open_terminal()
    local lines = {}
    for i = 1, 20 do
      lines[#lines + 1] = 'L' .. i .. '\r\n'
    end
    send(table.concat(lines))
    expect_lines({ 'L17', 'L18', 'L19', 'L20', '' })

    send('\027[?1049h\027[HALT\027[2;2Hwork')
    expect_lines({ 'L17', 'L18', 'ALT', ' work', '' })
    screen:try_resize(12, 8)
    send('X')
    expect_lines({ 'ALT', ' workX', '', '', '', '', '', '' })

    send('\027[?1049l')
    expect_lines({ 'L17', 'L18', 'L19', 'L20', '', '', '', '' })
  end)
end)
