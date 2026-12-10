local N_ = vim.fn.gettext

local M = {}
local api = vim.api

--- Resume in the input loop, not inside a picker or a fast callback.
--- @private
function M.choose(win, buf, tick, pos, idx, width, refreshed)
  if api.nvim_get_current_win() ~= win or api.nvim_get_current_buf() ~= buf then
    return
  end
  if pos[1] > api.nvim_buf_line_count(buf) then
    return
  end
  api.nvim_win_set_cursor(win, pos)
  local rank = api.nvim_buf_get_changedtick(buf) == tick and idx or nil
  vim.spell._choose(rank, width, refreshed)
end

--- @class vim._core.spell.Suggestion
--- @field word string The suggested replacement.
--- @field extra? string Text replaced when wider than the bad span.
--- @field score integer Primary score.
--- @field altscore? integer Secondary score (only set when 'spellsuggest' contains "double" or "best").
--- @field salscore? boolean True if the score came from sound-alike comparison (only set alongside `altscore`).

--- Implements `spell_suggest()` (`z=`) via vim.ui.select().
---
--- The picker may return asynchronously. Its rank belongs to the text shown
--- in this window; changing that text requires a fresh choice.
---
--- @param items vim._core.spell.Suggestion[]
--- @param bad string The misspelled word being replaced.
--- @param row integer
--- @param col integer
--- @param width integer? Visual selection width in bytes.
--- @param refreshed boolean
function M.select_suggest(items, bad, row, col, width, refreshed)
  local win, buf = api.nvim_get_current_win(), api.nvim_get_current_buf()
  local tick = api.nvim_buf_get_changedtick(buf)
  vim.ui.select(items, {
    prompt = N_('Change "%s" to:'):format(bad),
    kind = 'spell',
    format_item = function(s)
      local extra = s.extra and (' < "' .. s.extra .. '"') or ''
      local score = ''
      if vim.o.verbose > 0 then
        score = s.altscore
            and (' (%s%d - %d)'):format(s.salscore and 's ' or '', s.score, s.altscore)
          or (' (%d)'):format(s.score)
      end
      return ('"%s"%s%s'):format(s.word, extra, score)
    end,
  }, function(_, idx)
    if not idx or not items[idx] then
      return
    end
    -- As with other built-in pickers, queued input works during "Press ENTER".
    local cmd = ('<Cmd>lua require("vim._core.spell").choose(%d,%d,%d,{%d,%d},%d,%s,%s)<CR>'):format(
      win,
      buf,
      tick,
      row,
      col,
      idx,
      type(width) == 'number' and width or 'nil',
      tostring(refreshed == true)
    )
    vim.fn.feedkeys(vim.keycode(cmd), 'in')
  end)
end

return M
