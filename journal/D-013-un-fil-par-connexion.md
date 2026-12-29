# D-013 - Serveur TCP : un fil d'exécution par connexion

| Champ    | Valeur                          |
|----------|---------------------------------|
| Id       | D-013                           |
| Date     | 2026-12-28                      |
| Auteurs  | Ilia                            |
| Statut   | proposée                        |
| Commits  | *à compléter au premier commit* |

**Décision :** j'ai choisi l'option B : chaque connexion acceptée est servie dans son propre fil d'exécution
(`std::thread`), sans rien de partagé. Une connexion ne bloque jamais les autres.

## 1. Contexte

`palestre exec --listen <adresse>` doit accepter des connexions TCP. K.4 dit qu'il y a une seule exécution par
connexion, et que « le parallélisme s'obtient par une seconde connexion ». Les règles du projet interdisent
`async`, `tokio` et `futures`.

Chaque connexion a ses propres sessions (D-010) : rien n'est partagé entre deux connexions.

Le piège : un serveur qui sert une connexion à la fois marche tant que le client ferme chaque connexion avant d'ouvrir
la suivante, comme le script du prof. Mais un client qui garde une connexion ouverte et en ouvre une seconde reste
bloqué : la seconde attend la fin de la première, pour toujours.

## 2. Options envisagées

**A - Séquentiel.** Une connexion à la fois, sur le fil principal.

**B - Un fil par connexion.** `thread::spawn` pour chaque connexion acceptée.

**C - Un nombre fixe de fils.** Une file d'attente et quelques fils écrits à la main, car aucune crate permise ne le
fait.

| Critère                                   | A : séquentiel      | B : un fil par connexion        | C : nombre fixe de fils      |
|-------------------------------------------|---------------------|---------------------------------|------------------------------|
| Deux connexions ouvertes en même temps    | la seconde attend   | servies ensemble                | servies ensemble, dans la limite des fils |
| Un client lent bloque les autres          | oui                 | non                             | seulement si tous les fils sont pris |
| Code en plus                              | aucun               | une ligne (`thread::spawn`)     | une file et des fils à gérer |
| Nombre de fils                            | 1                   | un par connexion ouverte, sans limite | fixe                   |
| Performance (mesurée) : coût par connexion | aucun              | ~125 µs pour créer et finir un fil | aucun après le démarrage  |
| **Retenue**                               | non                 | **oui**                         | non                          |

### Performance mesurée

Créer un fil puis attendre sa fin, avec un petit programme temporaire hors du dépôt (`--release`, meilleur temps sur
5 séries de 2 000, 3 lancements, i9-13900H, WSL) : 123 à 130 µs.

Pourquoi : le système doit réserver une pile et ordonner un nouveau fil. Ce coût se paie une fois par connexion, pas
par message, et reste petit devant un aller-retour réseau et le travail du client.

## 3. Ce que l'assistant IA a proposé

L'assistant a écrit `crates/exec/src/server.rs` : le trait `Link` (recevoir et envoyer un message), `BinaryLink`
pour les trames binaires, `Stop`, la machine à états de K.4, `listen` et `serve_all` avec un fil par connexion. Il a
aussi écrit la sous-commande `palestre exec --listen`, 17 tests, la mesure et le premier jet de cette fiche.

Ce qu'il a décidé seul :

- un fil par connexion, alors que le plan de l'équipe proposait un serveur séquentiel ;
- en attendant l'hôte distant, un programme qui fait `SENSE`, `ACT` ou `RAND` ferme la connexion sans `RESULT`, ce
  que K.6 prévoit quand un rappel échoue.

Ce qu'il a corrigé lui-même : un import en double, enlevé avant la première compilation.

**Ce qui m'a convaincu de garder sa proposition :** le test `serves_several_tcp_connections_at_once` garde une
première connexion ouverte pendant qu'une seconde charge et lance un programme. C'est exactement le cas qui
bloquerait un serveur séquentiel. Et ça ne coûte qu'une ligne, sans verrou, puisque rien n'est partagé.

Vérifié :

- le test TCP : une connexion ouverte puis fermée tout de suite n'arrête pas le serveur, et deux connexions
  travaillent en même temps ;
- le corpus avec `scripts/demo-exec.py --mode tcp` : 56 cas sur 65 conformes, 0 divergent ; les 9 autres utilisent
  des rappels, pas encore branchés ;
- `cargo fmt`, `cargo clippy -D warnings` et `cargo test --workspace` passent ;
- la mesure du coût d'un fil (section 2).

## 4. Ce que nous avons décidé, et pourquoi

J'ai choisi B, pour quatre raisons :

1. **Pas de blocage.** Une connexion lente ou ouverte trop longtemps ne bloque pas les autres : c'est ce que K.4
   suppose, et ce qui comptera le jour de l'interopérabilité.
2. **La simplicité.** Une seule ligne de plus que A, et aucun verrou, car chaque connexion a ses propres sessions.
3. **Les règles du projet.** `std::thread` est permis, contrairement à `async`.
4. **Le coût est petit.** Environ 125 µs par connexion, pas par message.

J'écarte A : un client qui garde sa connexion ouverte bloquerait tout le monde. J'écarte C : une file et des fils à
écrire et à expliquer, pour un gain qui ne compte qu'avec des milliers de connexions.

Le défaut que j'accepte : le nombre de fils n'est pas limité. Un client qui ouvre des milliers de connexions crée des
milliers de fils. K.9 dit que le serveur n'a rien à protéger, et ce n'est pas un usage normal.

## 5. Ce qui nous ferait changer d'avis

- Si un test ou un autre groupe ouvre beaucoup de connexions et que le serveur s'essouffle : je limite le nombre de
  connexions servies en même temps, ou je passe à C.
- Si on ajoute le mode `--in`/`--out` : il sert une seule connexion, donc il appelle `serve` directement, sans fil.
- Si une version de la spec demande de partager quelque chose entre connexions : il faudra un verrou, et je
  reviendrai sur cette fiche.
