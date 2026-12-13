# Diretrizes para Agentes de IA

Este documento define as regras e convenções que agentes de IA devem seguir ao contribuir neste repositório.

---

## Regras Gerais

1. **Idioma**: Commits, comentários de PR e documentação em português (exceto código e nomes técnicos).
2. **Commits**: Usar Conventional Commits em português — `feat:`, `fix:`, `docs:`, `ci:`, `refactor:`, `style:`, `chore:`.
3. **Sem testes obrigatórios**: Não adicione testes a menos que explicitamente solicitado.
4. **Não quebre o build**: Toda alteração deve manter o projeto compilável.
5. **Versionamento (MUITO IMPORTANTE)**: Sempre que fizer alterações que resolvem problemas ou adicionam features, você **DEVE** fazer o bump da versão (ex: de `1.10.16` para `1.10.17`) em **TODOS** os 3 locais:
   - `package.json` → `"version"`
   - `src-tauri/Cargo.toml` → `version`
   - `src-tauri/tauri.conf.json` → `"version"`

---

## Fluxo de Release Automático (GitHub Actions)

- **Nunca gere o APK/instalador na máquina local para entrega.** Todo build oficial é feito no GitHub Actions.
- **Validação de branches** (`.github/workflows/ci.yml`): todo push em branch que não seja a `main` (e PRs para a `main`) roda `npm run build` (tsc + vite), `cargo check` e o build do APK Android de debug. O APK de teste fica como *artifact* da execução. Valide a branch aqui antes de levar para a `main`.
- **O repositório já possui GitHub Actions configurado para release automático.**
- **Cada push na `main` com mudança na versão gera uma nova release.** O workflow lê a versão do `package.json`, cria a tag e faz o build do instalador.
- **Para atualizar o app e entregar a correção/feature:** Você só precisa bumpar a versão nos 3 arquivos citados acima e fazer o push.
- Pushes que alteram apenas `.md` ou `.github/**` não disparam build (economia de CI).

---

## Arquitetura

| Camada | Tecnologia | Localização |
|--------|-----------|-------------|
| Backend | Rust + Tauri 2 | `src-tauri/src/` |
| Frontend | React 19 + TypeScript | `src/` |
| Banco de dados | SQLite (rusqlite) | Runtime: AppData ou modo portátil |
| Estilização | Tailwind CSS v4 | Classes inline nos componentes |
| Ícones | Phosphor Icons | `@phosphor-icons/react` |
| Mobile Proxy | TCP HTTP Server (Rust) | Para bypass do WebView no Android |

---

## Convenções de Código

### Rust (Backend)
- Módulos em `src-tauri/src/commands/` — um arquivo por domínio
- Comandos Tauri com `#[tauri::command]`
- Serialização com `serde` usando `#[serde(rename_all = "camelCase")]`
- Erros convertidos com `.map_err(|e| e.to_string())`

### TypeScript (Frontend)
- Componentes funcionais com hooks
- Tipos em `src/types/`
- API calls centralizadas em `src/lib/store.ts`
- Hooks customizados em `src/hooks/`
- i18n via `useI18n()` — todas as strings de UI devem usar o sistema de tradução

---

## i18n (Internacionalização)

- Arquivo de traduções: `src/lib/i18n.ts`
- Idiomas suportados: `en`, `pt-BR`
- Padrão: `pt-BR`
- Ao adicionar strings de UI, adicione a chave em AMBOS os idiomas
- Use `const t = useI18n()` nos componentes e `t.chave` para acessar

---

## Tela Cheia do Vídeo no Android

- O WebView do Tauri/wry **encerra imediatamente** qualquer `element.requestFullscreen()` (o `RustWebChromeClient` chama `onCustomViewHidden()` dentro de `onShowCustomView`), e `screen.orientation.lock()` não funciona no WebView. **Não dependa dessas APIs no Android.**
- A tela cheia é nativa: `src-tauri/gen/android/app/src/main/java/com/ckourse/app/MainActivity.kt` expõe `window.CkourseNative.setVideoFullscreen(boolean)` via `@JavascriptInterface` (registrado em `onWebViewCreate`). Ela força paisagem (`SENSOR_LANDSCAPE`), esconde barras de status/navegação (modo imersivo), usa a área do notch e mantém a tela ligada. O botão voltar sai da tela cheia e avisa o frontend com o evento `ckourse:native-fullscreen-exit`.
- No frontend (`src/lib/nativeFullscreen.ts` + `VideoPlayer.tsx`), o container do player vira um overlay `fixed inset-0` e o `<html>` recebe `data-video-fullscreen`, que esconde todos os elementos marcados com `data-app-chrome` (barra superior e navegação inferior).
- **Nenhum ancestral do player pode ter `transform`/`filter`** depois das animações de entrada (use `transform: none`), senão o `position: fixed` deixa de cobrir a tela.
- Se mudar o nome da classe/métodos da ponte, atualize a regra em `src-tauri/gen/android/app/proguard-rules.pro`.

## Modo Portátil

- Detectado pela presença de arquivo `.portable` na mesma pasta do executável
- Quando portátil, o banco SQLite vai em `./data/ckourse.db` relativo ao exe
- Módulo: `src-tauri/src/portable.rs`

---

## Integração com APIs e Nuvem (Google Drive)

- **Proxy GDrive (`gdrive://`)**: Sempre que o app precisar reproduzir vídeos da nuvem, NÃO injete a URL externa diretamente no frontend (para evitar bloqueio anti-bot com muitas requisições Range). Use o protocolo `gdrive://`, que faz o backend Rust (`gdrive_protocol.rs`) atuar como proxy utilizando `reqwest`.
- **OAuth offline**: O app processa callbacks localmente em `127.0.0.1:3456`. Não modifique esse comportamento sem repensar o fluxo de PWA/Mobile.
- **Sincronismo Nuvem (Smart Merge)**: O app realiza um sincronismo automático com o Google Drive de forma offline-first. Em vez de sobrescrever o banco local de forma destrutiva, ele usa `ATTACH DATABASE` no Rust para amarrar o banco remoto baixado com o local. Atualiza registros antigos localmente usando `UPDATE ... FROM remote WHERE remote.updated_at > local.updated_at`. Anotações e favoritos usam `INSERT OR IGNORE`.
  - **Pull → merge → push** (`backup_database_to_drive` em `commands/drive.rs`): antes de enviar, se o `modifiedTime` do arquivo na nuvem for diferente do `gdrive_last_sync_time` local, o backend baixa e mescla primeiro. Um dispositivo nunca sobrescreve na nuvem o que outro enviou.
  - **Snapshot consistente**: o upload usa `VACUUM INTO` (nunca leia o `.db` direto do disco, pois pode pegar o arquivo no meio de uma escrita/checkpoint).
  - **Merge atômico e validado**: o banco baixado passa por `PRAGMA quick_check` e o merge roda dentro de uma transação (`BEGIN IMMEDIATE`/`COMMIT`/`ROLLBACK`). Antes de cada merge é gerado `ckourse_safety_backup.db`.
  - **Operações serializadas**: backup/restore usam um lock global (`sync_lock()`), nunca rodam em paralelo.
  - **Frontend** (`src/lib/store.ts`): toda escrita chama `triggerDebouncedSync()`, que marca o banco como "sujo" em `localStorage` (`ckourse:sync-dirty`, sobrevive ao app ser morto) e agenda o envio para 15s depois. `flushPendingSync()` envia na hora quando o app vai para segundo plano/minimiza (`visibilitychange`/`pagehide`, no `App.tsx`). Na inicialização, envia se a nuvem mudou **ou** se ficou algo pendente.
  - **Não use `onCloseRequested` bloqueante** para sincronizar: sem a permissão `core:window:allow-destroy` a janela não fecha. A persistência local já é imediata (SQLite) e o envio pendente é retomado na próxima abertura.
  - **`updated_at` é o relógio do merge**: só atualize `updated_at` de linhas que realmente mudaram (ex.: `set_last_watched` só toca as aulas cujo `is_last_watched` muda). Atualizar em massa faz linhas antigas "vencerem" o merge e apagarem progresso de outro dispositivo.
- **Posição do vídeo**: `CourseDetail.tsx` salva a posição a cada 10s enquanto o vídeo avança e imediatamente ao ir para segundo plano, além de pause/troca de aula/saída da página.
---

## Estrutura de Pastas Importante

```
src/
├── components/       # Componentes React reutilizáveis
├── pages/            # Páginas (rotas)
├── hooks/            # Hooks customizados
├── lib/              # Utilitários, store, i18n, constantes
├── types/            # Tipos TypeScript
└── assets/           # Ícones, animações Lottie

src-tauri/src/
├── commands/         # Comandos Tauri (API pro frontend)
├── db.rs             # Schema e queries SQLite
├── parser.rs         # Parser de pastas de curso
├── portable.rs       # Lógica de modo portátil
├── subtitle.rs       # Manipulação de legendas
├── tcp_proxy.rs      # Servidor HTTP local (127.0.0.1) para burlar limites do Android WebView em streams de vídeo
├── video_protocol.rs # Streaming local via protocolo customizado (obsoleto para cloud)
└── gdrive_protocol.rs# Proxy de requests do Google Drive
```

---

## O Que NÃO Fazer

- Não commite secrets, chaves privadas ou tokens
- Não altere o `TAURI_SIGNING_PRIVATE_KEY` — ele está nos GitHub Secrets
- Não remova o arquivo `LICENSE`
- Não adicione dependências sem necessidade clara
- Não faça push direto em `main` sem bump de versão quando houver features novas
