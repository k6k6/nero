local t = require('test.testutil')
local n = require('test.functional.testnvim')()

local describe, it, before_each = t.describe, t.it, t.before_each
local eq, matches, pcall_err = t.eq, t.matches, t.pcall_err
local clear, command, api, fn = n.clear, n.command, n.api, n.fn

describe(':retab', function()
  before_each(clear)

  it('uses the new tab width for C indentation', function()
    command('setlocal tabstop=8 shiftwidth=0 expandtab')
    api.nvim_buf_set_lines(0, 0, -1, true, { 'int main() {', 'return 0;', '}' })
    command('1retab 4')
    command('normal! gg=G')
    eq(4, fn.indent(2))
  end)

  for _, option in ipairs({ 'tabstop', 'vartabstop' }) do
    it('updates indent folds after changing ' .. option, function()
      command('setlocal shiftwidth=4 foldmethod=indent ' .. option .. '=8')
      api.nvim_buf_set_lines(0, 0, -1, true, { 'top', '\tfirst', '\tsecond', 'end' })
      eq(2, fn.foldlevel(2))

      -- Leave the tabs on lines 2-3 untouched; their width changes with the option.
      command('1retab 4')
      eq(1, fn.foldlevel(2))
    end)
  end

  it('keeps list enabled when the argument is invalid', function()
    command('setlocal list')
    matches('E487:', pcall_err(command, 'retab -1'))
    eq(true, api.nvim_get_option_value('list', { win = 0 }))
  end)

  it('recomputes tab widths set by FileChangedRO even without a text change', function()
    api.nvim_buf_set_lines(0, 0, -1, true, { '\tindent\tkeep' })
    command('setlocal ts=8 expandtab nomodified readonly list')
    command('autocmd FileChangedRO <buffer> ++once setlocal ts=4 noreadonly')
    command('%retab -indentonly')
    eq({ '    indent\tkeep' }, api.nvim_buf_get_lines(0, 0, -1, true))
    eq(true, api.nvim_get_option_value('list', { win = 0 }))
  end)

  it('revisits earlier lines made eligible by FileChangedRO', function()
    api.nvim_buf_set_lines(0, 0, -1, true, { '  first', '\tsecond' })
    command('setlocal ts=8 noexpandtab nomodified readonly')
    command('autocmd FileChangedRO <buffer> ++once setlocal vts=2 noreadonly')
    command('%retab!')
    eq({ '\tfirst', '\tsecond' }, api.nvim_buf_get_lines(0, 0, -1, true))
    command('undo')
    eq({ '  first', '\tsecond' }, api.nvim_buf_get_lines(0, 0, -1, true))
  end)

  it('converts only the reloaded range to the explicitly requested tab width', function()
    local file = t.tmpname()
    t.finally(function()
      os.remove(file)
    end)
    local reloaded = { '\tbefore', '\tnew first', '\tnew last', '\tafter' }
    eq(0, fn.writefile({ '\tbefore', 'old first', '\told last', '\tafter' }, file))
    command('edit ' .. fn.fnameescape(file))
    command('setlocal ts=8 noexpandtab readonly')
    eq(0, fn.writefile(reloaded, file))
    n.exec([[autocmd FileChangedRO <buffer> ++once silent edit!
      \ | setlocal vts=4 noreadonly | let &l:undolevels = &l:undolevels]])
    command('2,3retab 2')
    eq({ '\tbefore', '\t\tnew first', '\t\tnew last', '\tafter' }, fn.getline(1, '$'))
    eq('2', api.nvim_get_option_value('vartabstop', { buf = 0 }))
    command('undo')
    eq(reloaded, fn.getline(1, '$'))
  end)

  it('does not request write access for a range without a tab change', function()
    api.nvim_buf_set_lines(0, 0, -1, true, { 'one word', '  indented' })
    command('setlocal noexpandtab nomodified readonly')
    command('autocmd FileChangedRO <buffer> ++once setlocal noreadonly')
    command('%retab')
    eq(true, api.nvim_get_option_value('readonly', { buf = 0 }))
    eq(false, api.nvim_get_option_value('modified', { buf = 0 }))
  end)

  it('uses the display widths of composed and wide text before a tab', function()
    local composed, wide = 'a' .. fn.nr2char(0x301), fn.nr2char(0x754c)
    api.nvim_buf_set_lines(0, 0, -1, true, { composed .. '\tx', wide .. '\tx' })
    command('setlocal ts=4 expandtab list')
    command('%retab')
    eq({ composed .. '   x', wide .. '  x' }, fn.getline(1, '$'))
  end)

  it('keeps the cursor position set by an OptionSet callback in another buffer', function()
    local other = api.nvim_create_buf(true, false)
    api.nvim_buf_set_lines(other, 0, -1, true, { 'some text' })
    command('autocmd OptionSet tabstop buffer ' .. other .. ' | call cursor(1, 6)')
    command('retab 4')
    eq(other, api.nvim_get_current_buf())
    eq({ 1, 5 }, api.nvim_win_get_cursor(0))
  end)
end)
