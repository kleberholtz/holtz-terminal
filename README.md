<p align="center">
  <img src="assets/logo.svg" width="128" alt="Logo do Holtz Terminal">
</p>

<h1 align="center">Holtz Terminal</h1>

<p align="center">
  Terminal com guias para shell local, WSL e SSH, no estilo do Windows Terminal.<br>
  Feito em Rust com <a href="https://crates.io/crates/gpui">GPUI</a>, para Windows, Linux e macOS.
</p>

## Recursos

- **Guias:** reordene arrastando; renomeie, duplique e divida com o botão direito.
- **Painéis divididos:** lado a lado ou empilhados, com redimensionamento e zoom.
- **SSH:** usa o `ssh` do sistema, com suas chaves, agente e `~/.ssh/config`. Cada host vira um perfil.
- **Chaves SSH:** gere, copie, proteja com senha e autorize suas chaves nos servidores.
- **WSL:** as distros instaladas aparecem sozinhas no menu.
- **Configurações na interface:** fonte, 6 esquemas de cores, perfis e todos os atalhos.
- **Emulação completa:** truecolor, mouse (vim, tmux, htop), seleção, histórico e colagem segura.

## Instalação

Baixe o pacote do seu sistema em [Releases](https://github.com/kleberholtz/holtz-terminal/releases).

Para compilar:

```sh
cargo run --release
```

No Debian/Ubuntu, instale antes:

```sh
sudo apt install pkg-config libfontconfig-dev libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
```

## Atalhos principais

| Ação | Atalho |
| --- | --- |
| Nova guia / fechar painel | `Ctrl+Shift+T` / `Ctrl+Shift+W` |
| Próxima guia / guia anterior | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Dividir à direita / abaixo | `Alt+Shift++` / `Alt+Shift+-` |
| Mudar de painel | `Alt+setas` |
| Copiar / colar | `Ctrl+Shift+C` / `Ctrl+Shift+V` |
| Conexão SSH rápida | `Ctrl+Shift+O` |
| Configurações | `Ctrl+,` |

A lista completa, editável, fica em **Configurações → Atalhos**.
