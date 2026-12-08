# Escopo da primeira versão

Nome temporário: `project-tracker`.

## Problema

O Linear tem a melhor experiência de rastreio de issues, mas o plano grátis trava em 250 issues e o pago custa US$ 10 a 12 por mês para sempre. O GitHub Issues + Projects é grátis, ilimitado, já tem vínculo com PR e MCP oficial, mas a interface é lenta e pouco agradável. Os clientes prontos (Gitsu, githq) cobram pelas partes que importam ou pecam no acabamento.

## Objetivo

Um cliente de desktop para GitHub Issues + Projects com a velocidade e o acabamento do Linear, para um desenvolvedor só que trabalha com agentes.

O GitHub é o backend inteiro. Este app não tem servidor próprio.

## Princípios

1. **O GitHub é a fonte da verdade.** O banco local é um cache que pode ser apagado e reconstruído a qualquer momento.
2. **Toda leitura vem do banco local.** A tela nunca espera a rede para mostrar algo.
3. **Toda escrita é otimista.** A tela muda na hora; a rede confirma ou desfaz depois.
4. **Tudo pelo teclado.** Nenhuma ação da primeira versão exige mouse.
5. **Nada que o GitHub não guarde.** Se um dado não cabe em issue, label ou campo de Project, ele não existe na primeira versão. Assim os agentes, o `gh` e o site enxergam o mesmo que o app.

## Fora da primeira versão

- Vários usuários, permissões e colaboração em tempo real.
- Celular e versão web.
- Caixa de entrada de notificações e triagem.
- Roadmap, linha do tempo e gráficos.
- Recursos de IA dentro do app.
- MCP próprio (os agentes usam o MCP oficial do GitHub).
- Editar Pull Requests (aparecem só como vínculo na issue).

## Do Linear para o GitHub

| Conceito do Linear | No GitHub |
|---|---|
| Workspace | Conta ou organização |
| Time | Repositório |
| Projeto | Project (v2) |
| Issue `DEV-123` | Issue `#123` do repositório |
| Status | Campo `Status` do Project (seleção única) |
| Prioridade | Campo `Prioridade` do Project (seleção única) |
| Estimativa | Campo numérico do Project |
| Ciclo | Campo de iteração do Project |
| Sub-issue | Sub-issue nativa |
| Label | Label |
| Marco | Milestone |
| Bloqueia / bloqueada por | Dependência nativa entre issues |
| PR vinculado | `Closes #123` no PR |

## Telas

1. **Lista de issues.** Agrupada por status, com filtro por label, prioridade, ciclo e texto. É a tela inicial.
2. **Quadro.** As mesmas issues em colunas por status, com mover por teclado e por arrastar.
3. **Detalhe da issue.** Título, descrição em Markdown, campos na lateral, sub-issues, PRs vinculados e comentários.
4. **Paleta de comandos** (`Ctrl+K`). Toda ação do app é alcançável por ela.
5. **Criar issue** (`C`). Modal rápido, com título, descrição e campos.
6. **Visão entre projetos.** Lista única com issues de vários repositórios e Projects.
7. **Configuração.** Login, escolha de repositórios e Projects, estado da sincronização.

## Teclado

Segue as convenções do Linear onde elas existem, para não reaprender nada:

- `C` cria, `E` edita, `Enter` abre, `Esc` volta.
- `J`/`K` ou setas navegam, `X` seleciona, `Shift` estende a seleção.
- `S` muda status, `P` muda prioridade, `L` muda labels, `A` atribui.
- `G` seguido de uma letra navega entre telas.
- `/` foca a busca, `Ctrl+K` abre a paleta.
- Ações em lote funcionam sobre a seleção.

## Modelo de dados local

SQLite, um arquivo por conta. Tabelas da primeira versão:

- `repositorio`, `projeto`, `campo_projeto`, `opcao_campo`
- `issue` (com o `node_id` do GitHub, número, título, corpo, estado, datas)
- `item_projeto` e `valor_campo` (os valores dos campos do Project por issue)
- `label`, `issue_label`, `milestone`, `usuario`, `issue_responsavel`
- `comentario`
- `sub_issue` e `dependencia`
- `pr_vinculado`
- `fila_escrita` (mutações pendentes, com tentativa, erro e estado anterior para desfazer)
- `cursor_sincronizacao` (por repositório e Project: data da última leitura e ETag)

Busca textual por FTS5 sobre título, corpo e comentários.

## Sincronização

**Leitura inicial.** Pagina todas as issues e itens dos Projects escolhidos por GraphQL e grava no banco. Mostra progresso.

**Leitura incremental.** Em intervalo curto com a janela em foco e longo fora de foco:

- Issues: lista com `since` igual à última leitura, usando ETag para não gastar cota quando nada mudou. Cobre título, corpo, estado, labels e comentários.
- Itens de Project: relê os itens com o filtro `updated:>=<dia da última leitura>` e descarta os que têm `updatedAt` do item anterior à última leitura. Cobre status, prioridade, ciclo e demais campos.
- Vínculos (sub-issue e dependência): relê os vínculos das issues abertas em intervalo mais longo, porque nenhuma data muda quando eles mudam.

As três leituras são necessárias. Ver "Prova da API".

**Escrita.** Cada ação grava no banco local, entra na `fila_escrita` e a tela atualiza na hora. Um trabalhador envia a fila em ordem. Se o GitHub recusar, o app desfaz a mudança local e avisa.

**Conflito.** Vale a última escrita por campo. Se o GitHub tiver um valor mais novo que o estado anterior guardado na fila, o do GitHub ganha e o app avisa.

**Cota.** A API dá 5.000 pontos por hora. O app mostra a cota restante na configuração e alonga o intervalo quando ela cai.

## Arquitetura

- **Electron + React + TypeScript.**
- **Processo principal:** SQLite (`better-sqlite3`), motor de sincronização, cliente GraphQL e guarda do token.
- **Tela:** lê e escreve só por IPC tipado; não fala com a rede.
- **Motor de sincronização isolado** da tela e do Electron, testável em memória com um GitHub falso.
- **Login:** fluxo de dispositivo do OAuth do GitHub; token guardado pelo cofre do sistema (`safeStorage`).

## Agentes

Os agentes usam o MCP oficial do GitHub, com o conjunto de ferramentas de Projects habilitado. Como o app só guarda o que o GitHub guarda, o que o agente muda aparece no app na próxima sincronização, e vice-versa.

Um MCP próprio só entra se uma lacuna do oficial (campos de iteração, dependências) atrapalhar de verdade.

## Marcos

| Marco | Entrega | Como conferir |
|---|---|---|
| 0. Prova da API | Script que lê e escreve issue, campos de Project, sub-issue e dependência | Responde as perguntas de "Riscos" |
| 1. Motor de leitura | Leitura inicial e incremental para o SQLite | Teste com GitHub falso; banco confere com o repositório real |
| 2. Lista e detalhe | Lista agrupada, detalhe, navegação por teclado | Abrir uma issue em menos de 100 ms com 2.000 issues no banco |
| 3. Escrita otimista | Criar, editar, mudar status e prioridade, comentar | Teste de recusa da rede desfaz a tela |
| 4. Paleta e lote | `Ctrl+K`, seleção múltipla, ações em lote | Todas as ações alcançáveis sem mouse |
| 5. Quadro e visão entre projetos | Quadro por status; lista de vários repositórios | Uso diário no lugar do Gitsu por uma semana |

## Medidas de pronto

- Abrir o app e ver a lista: menos de 1 s, sem rede.
- Qualquer ação de teclado reflete na tela em menos de 50 ms.
- Mudança feita por agente aparece em até 30 s com a janela em foco.
- Apagar o banco local e sincronizar de novo não perde nada.

## Prova da API (marco 0)

Feita em 2026-12-08 contra este repositório (issues #1 a #3) e um Project de teste, com `gh api`.

| Pergunta | Resposta |
|---|---|
| Sub-issue lê e grava? | Sim, por REST (`/issues/N/sub_issues`) e GraphQL (`subIssues`). |
| Dependência lê e grava? | Sim, por REST (`/issues/N/dependencies/blocked_by`) e GraphQL (`blockedBy`). |
| Campo de iteração lê e grava? | Sim. Cria o campo, configura as iterações (`updateProjectV2Field`) e grava o valor no item (`iterationId`). |
| Mudar campo do Project muda a data da issue? | Não. Muda só o `updatedAt` do item do Project e do valor do campo. |
| Pôr a issue num Project muda a data da issue? | Não. |
| Vincular sub-issue ou dependência muda a data da issue? | Não, e a issue não volta na lista com `since`. |
| Dá para ordenar itens do Project por data? | Não. A única ordenação é `POSITION`. |
| Dá para filtrar itens do Project por data? | Sim, com `items(query: "updated:>=2026-12-08")`, só com precisão de dia. Com hora o filtro devolve zero. |
| Quanto custa ler 100 itens com os campos? | 1 ponto de 5.000 por hora. |

Consequências para o desenho:

- O `since` das issues não basta. O motor precisa das três leituras descritas em "Sincronização".
- A cota não é o gargalo: reler um Project de 2.000 itens inteiro custa cerca de 20 pontos.
- O token precisa do escopo `project` além de `repo`.

## Riscos e perguntas em aberto

1. **Data usada pelo filtro `updated:`.** Não ficou provado se ele olha a data do item ou a da issue, porque no teste as duas caíam no mesmo dia. Se for a da issue, mudanças de campo em issues antigas escapam do filtro e o motor relê o Project inteiro (barato, ver acima).
2. **Vínculos sem data.** Reler vínculos das issues abertas cresce com o número de issues. Medir com volume real e avaliar a linha do tempo de eventos como sinal.
3. **MCP oficial e iterações.** A API grava; falta conferir se o MCP oficial do GitHub expõe isso aos agentes.
4. **Nome e identidade.** O nome é temporário.
5. **Distribuição.** Uso pessoal primeiro; publicar como código aberto é decisão posterior.
