# D-005 — Lire le corpus public sans la crate `toml`

| Champ    | Valeur                          |
|----------|---------------------------------|
| Id       | D-005                           |
| Date     | 2026-12-31                      |
| Auteurs  | murx                            |
| Statut   | proposée                        |
| Commits  |                                 |

## 1. Contexte

Le sujet fournit 65 cas de test (`corpus/`, format décrit dans `FORMAT.md`). Chaque cas contient `program.pbc`,
`case.toml` (l'entrée de chaque exécution) et `expected.json` (les rappels attendus et le `RESULT`). Nous voulons les
rejouer à chaque `cargo test`, et pouvoir rejouer un cas inédit le jour de la soutenance.

Deux problèmes : la crate `toml` n'est pas dans la liste du README §3, et le corpus n'est pas dans notre dépôt.

## 2. Options envisagées

### Lire `case.toml`

**Option A — Un petit lecteur écrit à la main**, limité aux formes de `FORMAT.md` : une clé par ligne, `[[exec]]`, et
`mem = { 3 = 42 }`. Tout le reste est refusé, avec le numéro de la ligne.

**Option B — La crate `toml`.** Complète et sûre, mais hors liste : il faut l'accord du prof.

**Option C — Convertir les fichiers en JSON** avec un script, et versionner le résultat. Plus de TOML à lire, mais une
copie du corpus peut devenir fausse, et un cas inédit doit être converti avant d'être rejoué.

### Obtenir le corpus

**Option D — Un script qui le télécharge**, toujours à la même révision, utilisé par la CI et par `demo.sh`.

**Option E — Le copier dans notre dépôt.** Rien à télécharger, mais nous publierions une copie du travail du prof.

**Option F — Un sous-module git.** La révision est fixée par git, mais un `git clone` simple donne un dossier vide, et
chacun a déjà un clone au même endroit.

## 3. Ce que l'assistant IA a proposé

A et D. Il a écrit la crate `conformance`, le script `get-corpus.sh`, les tests et cette fiche. Ses choix :

- **une ligne non comprise est une erreur**, jamais une ligne ignorée : sinon un cas pourrait passer sans avoir testé ce
  qu'il décrit. `answers` est la seule exception, car `expected.json` contient les mêmes réponses à côté de chaque
  question ;
- un `Host` qui suit le script : il compare chaque question de la machine à la question attendue avant de répondre, et
  s'arrête à la première différente ;
- la comparaison suit l'ordre de `FORMAT.md` (rappels, gaz, faute, action, trace, mémoire) et ne montre que la première
  différence, avec la clause de la spec à lire ;
- si la version de la spec diffère (`MAJEUR.MINEUR`), le cas est refusé en nommant les deux versions (H.1) ;
- si le corpus est absent, le test **échoue** et donne la commande à lancer. Un test sauté passerait inaperçu.

Vérifié :

- les 65 cas passent (68 exécutions) ;
- 420 cas modifiés exprès (un champ de `expected.json` changé à la fois) échouent tous, au bon champ ;
- sur 8 erreurs mises exprès dans le moteur, le corpus en trouve 6. Les 2 autres (une action ratée notée comme réussie,
  et `JZ` qui saute sur un nombre négatif) ne sont testées par aucun cas public, mais nos tests de `vm` les trouvent.

Limite : ce test appelle le moteur directement. Il ne teste pas le serveur `exec` ; pour cela, il y a le script
`demo-exec.py` du sujet. Et le corpus public ne contient ni `RAND`, ni capteur refusé, ni action ratée : seuls
nos propres tests les vérifient.

> *À compléter par l'équipe : ce qui nous a convaincus de garder cette proposition.*

## 4. Ce que nous avons décidé, et pourquoi

> *Brouillon proposé par l'assistant — à relire et reformuler par l'équipe avant de passer en « adoptée ».*

A : le format est petit et décrit en une page, et nous restons dans la liste des crates permises. D : la révision fixe
rend le résultat reproductible, sans recopier le corpus.

## 5. Ce qui nous ferait changer d'avis

> *Brouillon — à compléter par l'équipe.*

- Un cas caché utilise une forme de TOML que nous refusons, et l'ajouter demande plus de quelques lignes : on demanderait
  l'accord pour `toml`.
- Le dépôt du sujet n'est plus accessible : on copierait le corpus dans le nôtre, avec l'accord du prof.
