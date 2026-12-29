# D-010 - Sessions : un compteur et une liste

| Champ    | Valeur                          |
|----------|---------------------------------|
| Id       | D-010                           |
| Date     | 2026-12-28                      |
| Auteurs  | Ilia                            |
| Statut   | proposée                        |
| Commits  | *à compléter au premier commit* |

**Décision :** j'ai choisi l'option A : chaque `SUBMIT` accepté reçoit le numéro suivant (`"1"`, `"2"`...), et la
connexion garde ses programmes dans une simple liste de 16 places au plus. Les sessions disparaissent avec la
connexion.

## 1. Contexte

Un `SUBMIT` charge un programme, et le serveur répond `SESSION` avec un identifiant. Le client renvoie cet
identifiant dans ses `EXEC`. Ce que la spec impose (K.4, K.7, K.8) :

| Règle | Ce que mon serveur doit faire |
|---|---|
| identifiant de 1 à 64 caractères dans `[A-Za-z0-9_-]` | le choisir dans ce jeu, c'est le serveur qui décide |
| au plus `sessions_max` sessions par connexion | annoncer 16 dans `READY`, refuser la 17e avec `too_many_sessions`, sans fermer |
| `EXEC` sur une session inconnue | `no_such_session`, sans fermer |
| un `EXEC` ne détruit pas la session | un programme peut tourner plusieurs fois |
| pas de hasard côté serveur (K.5) | les mêmes trames doivent donner les mêmes réponses |

Le piège : choisir un identifiant ou une structure qui complique la limite de 16, ou qui rend le serveur
imprévisible.

## 2. Options envisagées

**A - Un compteur et une liste.** Les identifiants sont `"1"`, `"2"`... ; pour trouver une session, je parcours la
liste.

**B - Un compteur et une `HashMap`.** Mêmes identifiants, mais rangés dans une table de hachage.

**C - L'empreinte SHA-256 comme identifiant.** Le même programme envoyé deux fois garde le même identifiant.

**D - Un jeton au hasard**, tiré avec la crate `rand`.

| Critère                                     | A : compteur + liste | B : compteur + `HashMap` | C : empreinte              | D : hasard      |
|---------------------------------------------|----------------------|--------------------------|----------------------------|-----------------|
| Mêmes trames, mêmes réponses (K.5)          | oui                  | oui                      | oui                        | non             |
| Compter la limite de 16                     | la longueur de la liste | la taille de la table | à part : deux `SUBMIT` identiques font une seule session | la taille |
| Code à écrire et à expliquer                | le plus court        | un peu plus              | plus : comparer des empreintes | plus : une crate de plus |
| Performance (mesurée) : retrouver une session | 4 à 43 ns          | 23 à 32 ns               | comme B                    | comme B         |
| **Retenue**                                 | **oui**              | non                      | non                        | non             |

### Performance mesurée

Recherche d'une session parmi 16, avec un petit programme temporaire hors du dépôt (`--release`, meilleur temps sur
5 séries d'un million, 3 lancements, i9-13900H, WSL).

| Recherche          | A : liste | B : `HashMap` |
|--------------------|-----------|---------------|
| la 1re session     | ~4 ns     | ~28 ns        |
| la 16e session     | ~41 ns    | ~31 ns        |
| une session inconnue | ~42 ns  | ~23 ns        |

Pourquoi : avec 16 éléments au plus, parcourir la liste coûte autant que calculer le hachage de la clé. Dans les
deux cas, c'est environ 200 fois moins que lire le JSON d'un `EXEC` (~7,5 µs, D-018).

## 3. Ce que l'assistant IA a proposé

L'assistant a écrit `crates/exec/src/session.rs` (`Sessions`, `SESSIONS_MAX` et 4 tests), `SessionId::from_number`,
la partie du serveur qui s'en sert (`SUBMIT` et `EXEC`), le programme de mesure et le premier jet de cette fiche.

Ce qu'il a décidé seul : le serveur charge le programme **avant** de regarder s'il reste de la place. Un mauvais
programme donne donc toujours `bad_program`, même sur une connexion pleine ; un bon programme sur une connexion
pleine donne `too_many_sessions`.

Ce qu'il a corrigé lui-même : un test attendait un `code_len` de 8 au lieu de 10, corrigé avant la première
exécution.

**Ce qui m'a convaincu de garder sa proposition :** le test
`a_17th_submit_is_refused_but_the_connection_stays_open` montre que la 17e session est refusée et que la 16e reste
utilisable juste après. Les identifiants ne sont que des chiffres, donc ils sont toujours valides. Et la mesure ne
donne aucune raison de prendre une `HashMap`.

Vérifié :

- 4 tests dans `session.rs` : la numérotation, le même programme deux fois, la 17e refusée, une session inconnue ;
- les tests du serveur : `SESSION` avec l'empreinte et `code_len`, la 17e refusée sans fermer, une session inconnue
  refusée sans fermer, deux `EXEC` sur la même session ;
- le corpus avec `scripts/demo-exec.py --mode tcp` : 56 cas sur 65 conformes, 0 divergent ; les 9 autres utilisent
  des rappels, pas encore branchés ;
- la mesure de A contre B (section 2).

## 4. Ce que nous avons décidé, et pourquoi

J'ai choisi A, pour quatre raisons :

1. **La simplicité.** Une liste et un compteur : rien de plus à expliquer.
2. **Le déterminisme.** Les mêmes trames donnent les mêmes identifiants.
3. **La limite.** La limite de 16, c'est la longueur de la liste.
4. **La vitesse ne départage pas.** Pour 16 sessions, la liste est aussi rapide que la table (mesure).

J'écarte B : pas plus rapide pour 16 éléments, et plus de code. J'écarte C : deux `SUBMIT` du même programme
partagent une session, ce qui complique le compte des 16 places. J'écarte D : il rend le serveur imprévisible et
ajoute une crate.

Le défaut que j'accepte : un `SUBMIT` sur une connexion pleine est chargé avant d'être refusé, donc un peu de
travail est perdu. Et le même programme envoyé deux fois prend deux places.

## 5. Ce qui nous ferait changer d'avis

- Si la v2 de la spec augmente beaucoup `sessions_max` (des milliers) : je passe à une `HashMap`, sans changer
  l'API de `Sessions`.
- Si un test caché attend `too_many_sessions` pour un mauvais programme sur une connexion pleine : je vérifie la
  place avant de charger.
- Si un client d'un autre groupe suppose que les identifiants sont des nombres qui se suivent : je ne change rien,
  K.4 le lui interdit, et je le note dans cette fiche.
