# D-011 — Le monde de l'arène et l'annulation d'un tour

| Champ    | Valeur                          |
|----------|---------------------------------|
| Id       | D-011                           |
| Date     | 2026-12-30                      |
| Auteurs  | murx                            |
| Statut   | proposée                        |
| Commits  | e745178                         |

## 1. Contexte

Le MVP demande un match entre deux agents `.pbc`. L'annexe E fixe les règles : l'ordre des agents et l'annulation d'un
tour fautif (E.2), les capteurs (E.3), les actions (E.4), la fin de partie (E.5). Elle laisse ouverts la taille de la
grille, les murs, les ressources, l'énergie de départ et la source de `RAND`.

Le point délicat est l'étape 4 de E.2 : après une faute, l'agent **et le monde** reviennent à l'instantané, mais pas le
gaz consommé, ni la trace, ni l'action tentée. Oublier un seul champ donne un match faux sans aucune erreur visible.

## 2. Options envisagées

### Option A — Jouer le tour sur une copie, et la garder s'il n'y a pas de faute

L'état (plateau, deux agents, générateur aléatoire) est copié avant le tour. Le programme agit sur la copie. Sans
faute, la copie devient l'état ; avec une faute, elle est jetée.

- Rien à restaurer, donc rien à oublier : un champ ajouté plus tard à l'état est annulé lui aussi.
- Une copie par agent et par tour, même quand il n'y a pas de faute. Elle alloue, mais avant le tour : la boucle
  d'exécution du moteur n'alloue toujours pas (D-008).

### Option B — Un journal des changements

Chaque action note ce qu'elle a changé, et une faute rejoue le journal à l'envers.

- Pas de copie du plateau.
- Chaque nouvelle action doit savoir s'annuler. Un oubli ne se voit que si un test combine cette action et une faute.

### Option C — Retarder les effets jusqu'à `HALT`

- Rien à annuler.
- Faux : après un `MOVE` réussi, `SENSE 0` doit déjà rendre la nouvelle position dans le même tour, et l'issue de `ACT`
  est empilée tout de suite.

## 3. Ce que l'assistant IA a proposé

L'assistant (Claude) a proposé l'option A et a écrit le crate `arena`, la commande `palestre match`, le script
`scripts/demo.sh` et les tests.

Ce qu'il a décidé là où la spec laisse le choix :

- **la carte** est un fichier texte, un caractère par case : `#` mur, `.` vide, `1` à `9` ressources, `A` et `B` les
  départs. Au plus 64 × 64, pour que la copie reste petite. Un mur ne peut pas porter de ressource : le type `Cell`
  l'interdit (E.3) ;
- **l'énergie de départ** vaut 100, réglable avec `--energy` ;
- **les identifiants** sont 0 et 1, comme dans les réponses à `SENSE 6` du corpus ;
- **`RAND`** vient d'un SplitMix64 écrit à la main (10 lignes), avec une graine `--seed`. La crate `rand` est permise,
  mais seulement pour les tests et la génération de cartes (README §3), et ses générateurs peuvent changer d'une version
  à l'autre : la même graine doit toujours rejouer le même match ;
- **le générateur fait partie de l'état**, donc une faute annule aussi ses tirages : E.2 donne la liste de ce qui n'est
  pas restauré, et l'aléa n'y est pas. Conséquence : un agent qui faute à cause d'un tirage retire le même nombre au tour
  suivant, et peut fauter ainsi jusqu'à ce que l'autre agent tire à son tour ;
- **l'énergie déborde en s'enveloppant**, comme toute l'arithmétique de la spec (section 0). Seuls des réglages extrêmes
  le montrent ;
- **`TAKE` sur une case vide réussit** et ramasse 0 : E.4 ne lui donne aucun cas d'échec.

Vérifié :

- chaque capteur, chaque action (succès et échec), la mort, les trois règles de départage ;
- 1 200 matchs entre programmes aléatoires, dans `cargo test` : un tour fautif ne change que l'énergie (et l'agent meurt
  si elle est épuisée), les ressources ne se créent jamais, deux agents vivants ne sont jamais sur la même case, et le
  même match rejoué donne exactement les mêmes tours ;
- plus de 42 000 matchs comparés à trois modèles Python écrits séparément d'après la spec, fautes et `DROP` compris :
  aucune différence. Ces modèles reprennent notre choix sur `RAND`, et ils ne sont pas dans le dépôt.

Ce qui a été corrigé après relecture : la première version du test sur les programmes aléatoires passait, mais ne
prouvait presque rien. Chaque programme refaisait la même action à chaque tour, donc aucun agent ne finissait un tour avec
des ressources. Le test compte maintenant les cas rencontrés (`MOVE`, `TAKE`, `DROP`, `EAT`, faute après une action, mort
avec des ressources, agents voisins) et échoue si l'un d'eux est trop rare.

Mesuré : `palestre match agents/harvester.pbc agents/harvester.pbc --energy 2000 --quiet`, compilé avec `--release`, joue
ses 500 tours en environ 2 ms, copies et démarrage compris.

> *À compléter par l'équipe : ce qui nous a convaincus de garder cette proposition.*

## 4. Ce que nous avons décidé, et pourquoi

> *Brouillon proposé par l'assistant — à relire et reformuler par l'équipe avant de passer en « adoptée ».*

Option A. L'annulation est correcte par construction, et la copie ne coûte presque rien à cette taille.

## 5. Ce qui nous ferait changer d'avis

> *Brouillon — à compléter par l'équipe.*

- Si on joue des tournois sur de très grandes cartes et que la copie domine le temps de calcul : on passerait à B.
- Si un autre groupe ne restaure pas l'aléa après une faute : nos matchs divergeraient, et il faudrait demander au prof.
- Si des agents restent bloqués sur le même tirage fautif dans de vrais matchs : on sortirait l'aléa de l'état copié.
