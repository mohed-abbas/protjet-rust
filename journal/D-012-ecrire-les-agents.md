# D-012 — Comment nous écrivons les agents

| Champ    | Valeur                          |
|----------|---------------------------------|
| Id       | D-012                           |
| Date     | 2026-12-30                      |
| Auteurs  | murx                            |
| Statut   | proposée                        |
| Commits  | e745178                         |

## 1. Contexte

Le match de démonstration demande deux agents « fournis sous forme de bytecode binaire » (README §2). Il faut donc des
fichiers `.pbc` dans le dépôt, mais un binaire ne se relit pas : il faut aussi pouvoir montrer d'où il vient et le
modifier.

La difficulté, ce sont les sauts. Leur distance se compte depuis l'instruction **suivante** (B.4), et ajouter une
instruction décale tous les sauts qui passent par-dessus.

## 2. Options envisagées

### Option A — Écrire les octets à la main, avec des commentaires

- Aucun outil.
- Chaque modification oblige à recalculer les sauts à la main. `harvester` en a 10.

### Option B — Un petit assembleur en Rust, dans un test

L'agent est une liste d'instructions `pbc::Instruction` et d'étiquettes. Une fonction d'environ 30 lignes calcule les
distances. Un test vérifie que les fichiers de `agents/` correspondent à ces sources.

- Les instructions sont vérifiées par le compilateur, et rien ne s'ajoute au binaire `palestre`.
- Il faut écrire du Rust pour écrire un agent.

### Option C — Attendre `palestre asm` (D-015)

- La meilleure forme pour écrire beaucoup d'agents.
- L'assembleur est un bonus qui n'est pas commencé, et le match est exigé par le MVP.

## 3. Ce que l'assistant IA a proposé

L'assistant (Claude) a proposé l'option B et a écrit `crates/arena/tests/agents.rs` avec deux agents :

- **`idler`** : un seul `HALT`. Il meurt quand son énergie est épuisée ;
- **`harvester`** : il mange s'il a faim, ramasse ce qu'il a sous les pieds, va vers une ressource voisine, et sinon
  marche tout droit en tournant devant les obstacles, et parfois au hasard. Il combine `SENSE 8` et `SENSE 13` avant de
  bouger, donc aucun de ses `MOVE` n'échoue.

Ce qu'il a dû corriger : son premier test exigeait que `harvester` porte encore quelque chose à la fin. C'est faux pour
certaines graines : il mange tout et gagne grâce à son énergie, ce que E.5 permet. Le test vérifie maintenant qu'il a
ramassé quelque chose et qu'il gagne.

Vérifié : les deux agents passent notre vérificateur statique (D-014). Sur les graines 0 à 99, avec l'énergie par défaut
(100), `harvester` bat toujours `idler`, sans faute et sans action ratée. Avec moins d'énergie, ce n'est plus garanti :
avec `--energy 30` et la graine 59, il trouve trop peu de ressources et meurt au tour 27, avant `idler`. Avec
`--eat-rate 2` ou moins, il ne gagne jamais (graines 0 à 99) : il mange toutes ses ressources pour presque rien.

Limite connue : devant un obstacle, il tourne toujours dans le même sens. Dans un petit recoin, il peut donc refaire
longtemps les mêmes pas avant qu'un tirage l'en sorte.

> *À compléter par l'équipe : ce qui nous a convaincus de garder cette proposition.*

## 4. Ce que nous avons décidé, et pourquoi

> *Brouillon proposé par l'assistant — à relire et reformuler par l'équipe avant de passer en « adoptée ».*

Option B. Elle donne tout de suite des agents lisibles et modifiables, sans dépendre d'un bonus.

## 5. Ce qui nous ferait changer d'avis

> *Brouillon — à compléter par l'équipe.*

- Quand `palestre asm` existera : on écrira les agents en texte, et ces sources Rust pourront disparaître.
