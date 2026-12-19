-- handforge: no AI completion in this project. Neovim reads this file when
-- 'exrc' is set (and asks you to trust it first). Installed by handforge; do
-- not edit.
vim.g.copilot_enabled = false
vim.g.codeium_enabled = false

vim.api.nvim_create_autocmd("LspAttach", {
  group = vim.api.nvim_create_augroup("handforge_no_ai", { clear = true }),
  callback = function(args)
    local client = vim.lsp.get_client_by_id(args.data.client_id)
    if client and client.name == "copilot" then
      vim.schedule(function()
        vim.lsp.stop_client(client.id)
      end)
    end
  end,
})
