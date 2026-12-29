# D-009 - Lecture des trames : vérifier la longueur avant d'allouer

| Champ    | Valeur                          |
|----------|---------------------------------|
| Id       | D-009                           |
| Date     | 2026-12-02                      |
| Auteurs  | Ilia                            |
| Statut   | proposée                        |
| Commits  | 6e746af                         |

**Décision :** j'ai choisi l'option D. Mon serveur lit l'en-tête de 5 octets, vérifie le type puis la longueur, et
seulement ensuite réserve la place exacte de la charge utile, sans la remplir de zéros, avant de la lire. C'est la
plus rapide des options simples : aussi rapide que A sur les petites trames, 2 fois plus rapide sur le plus gros
`SUBMIT`, environ 50 fois plus rapide face à un client qui ment sur la longueur.

## 1. Contexte

Tout ce qui arrive sur le réseau passe par la lecture des trames (K.2) : 1 octet de type, 4 octets de longueur
(`len`, big-endian), puis `len` octets de charge utile.

La spec m'impose :

- une borne de `len` selon le sens : 98 307 octets d'un client vers le serveur (la taille du plus gros `.pbc`),
  4 194 304 d'un serveur vers un client (un `RESULT` complet) ;
- une trame trop longue est refusée **avant toute allocation**, avec `ERROR bad_frame` puis fermeture ;
- un type hors de `0x11..=0x1D` donne aussi `bad_frame` ;
- une trame coupée par une déconnexion ferme la connexion **sans** `ERROR` (K.8).

Le piège est le même que pour le chargeur (D-006) : c'est l'en-tête qui annonce la taille. Un client peut annoncer
4 Go et ne rien envoyer.

Le même code doit servir des deux côtés : mon serveur lit les trames des clients, et le client de test lit celles du
serveur.

## 2. Options envisagées

Pour les quatre options, l'en-tête est lu et vérifié d'abord. Elles ne diffèrent que par la façon de lire la charge
utile.

**Option A - Un tampon rempli de zéros** (`vec![0; len]` puis `read_exact`). La plus courte à écrire.

**Option B - Un tampon qui grandit** (`Vec::new()` puis `take(len)` + `read_to_end`). On n'alloue que ce qui arrive.

**Option C - Un tampon fixe par connexion**, alloué une fois à la taille maximale et réutilisé pour chaque trame. La
charge utile est empruntée (`&[u8]`) et doit être utilisée avant de lire la trame suivante.

**Option D - La capacité exacte, sans zéros** (`Vec::with_capacity(len)` puis `take(len)` + `read_to_end`). Une
seule allocation, rien n'est écrit avant la lecture.

| Critère                                         | A : zéros            | B : tampon qui grandit | C : tampon fixe         | D : capacité exacte   |
|-------------------------------------------------|----------------------|------------------------|-------------------------|-----------------------|
| Alloue avant d'avoir vérifié `len`              | non                  | non                    | non                     | non                   |
| Face à un client qui annonce 98 307 et se tait  | 96 Ko remplis de zéros | quelques octets      | rien de plus            | 96 Ko réservés, jamais remplis |
| Allocations par trame                           | 1                    | plusieurs              | 0                       | 1                     |
| Ce que rend la lecture                          | une `Frame` à soi    | une `Frame` à soi      | une charge utile empruntée | une `Frame` à soi  |
| Simple à réutiliser (client de test, hôte distant) | oui               | oui                    | moins : durée de vie à gérer | oui              |
| Performance (mesurée, voir ci-dessous)          | lente sur les grosses trames et les menteurs | la plus lente sur les petites trames | **la plus rapide** | proche de C, sauf sur les petites trames |
| **Retenue**                                     | non (première version) | non                  | non                     | **oui**               |

### Performance mesurée

Les quatre options ont été chronométrées avec un petit programme temporaire, hors du dépôt : lecture depuis la
mémoire (sans réseau), compilation `--release`, meilleur temps sur 5 séries, 3 lancements (i9-13900H, WSL,
Rust 1.98.1). Les quatre donnent le même résultat sur chaque trame testée.

| Trame                                         | A           | B          | C        | D          |
|-----------------------------------------------|-------------|------------|----------|------------|
| `DREW` (12 octets)                            | 56-57 ns    | 116-124 ns | 11-12 ns | 57-60 ns   |
| `EXEC` (256 valeurs, 1 039 octets)            | 96-112 ns   | 349-385 ns | 32-38 ns | 90-105 ns  |
| `SUBMIT` maximal (98 307 octets)              | 9,7-10,4 µs | 5,3-6,6 µs | 5,3-6,4 µs | 5,0-5,2 µs |
| menteur : annonce 98 307 octets, en envoie 10 | 4,4-4,6 µs  | 116-163 ns | 5-6 ns   | 85-90 ns   |

Après le passage du code de A à D, une dernière mesure du vrai `read_frame` donne les chiffres de D : 5,0 à 5,1 µs
pour le plus gros `SUBMIT`, environ 90 ns face au menteur.

Pourquoi :

- **A** écrit `len` zéros, puis la lecture les écrase : la mémoire est parcourue deux fois. Face au menteur, elle
  remplit 96 Ko de zéros pour rien.
- **B** part d'un tampon vide qui grandit : plusieurs allocations et plusieurs appels de lecture, ce qui coûte cher
  sur les petites trames.
- **C** n'alloue jamais : sur une petite trame, il ne reste que la copie de quelques octets.
- **D** alloue une fois, à la bonne taille, et n'écrit rien avant de lire.

Ces temps sont petits à côté du réseau : un aller-retour TCP, même en local, se compte en dizaines de microsecondes.
Les différences qui comptent vraiment sont le plus gros `SUBMIT` et le client qui ment.

## 3. Ce que l'assistant IA a proposé

L'assistant a écrit `crates/exec/src/frame.rs`, ses 15 tests et le premier jet de cette fiche :

- `MessageType` : les 13 types de K.3, dont la valeur est l'octet envoyé sur le fil, avec `ALL`, `byte()` et
  `from_byte()` ;
- `read_frame(reader, max_len)` : lit les 5 octets d'en-tête, vérifie le type puis la longueur, puis lit la charge
  utile. Elle distingue `Closed` (rien reçu : fin normale), `Cut` (coupée en pleine trame : on ferme sans `ERROR`),
  et `UnknownType` / `TooLong`, les deux seules erreurs qui donnent `bad_frame` (`is_bad_frame()`) ;
- `write_frame(writer, kind, payload)` : écrit l'en-tête et la charge utile, sans vérifier la borne du sens, car
  c'est à celui qui lit de la vérifier (K.2) ;
- `MAX_CLIENT_LEN` et `MAX_SERVER_LEN`, définies dans `exec`, avec un test qui recalcule `8 + 8 × 4095 + 4 + 65535`.
  Le chargeur, qui a `pbc::MAX_FILE_LEN`, n'est pas encore mergé sur `main`.

Son erreur : sa première version utilisait l'option A (`vec![0; len]` + `read_exact`), présentée comme le choix
sûr et simple. En la mesurant contre les autres options, il a constaté qu'elle était la plus lente sur le plus gros
`SUBMIT` (deux fois plus lente) et face au menteur (environ 50 fois plus lente). Il a alors proposé l'option D, un
changement de quatre lignes, et une nouvelle mesure l'a confirmée.

Il a aussi écarté C, même si c'est la plus rapide : voir la section 4.

Ce qui m'a convaincu de garder sa proposition :

- Le test `refuses_a_payload_over_the_limit_without_reading_it` envoie seulement un en-tête qui annonce trop, et
  vérifie que la lecture s'est arrêtée après les 5 octets : la charge utile n'est jamais lue. Dans le code,
  l'allocation vient juste après cette vérification, jamais avant.
- Le test `a_frame_cut_anywhere_is_cut` coupe une trame valide à **chaque** position possible et vérifie qu'aucune ne
  donne `bad_frame`.
- Les chiffres : D garde la simplicité de A et corrige ses deux points faibles.

Vérifié :

- 15 tests unitaires : les deux bornes recalculées, les 13 types et seulement eux, l'aller-retour écriture puis lecture pour chaque type, l'en-tête
  big-endian, plusieurs trames à la suite, une charge utile exactement à la borne, une longueur au-dessus de la borne
  (refusée sans rien lire de plus), un type inconnu, le type vérifié avant la longueur, un flux vide, une coupure à
  chaque position, un menteur, une lecture interrompue puis reprise, une autre erreur de lecture ;
- la performance des quatre options, avec un programme de mesure temporaire non commité : résultats dans la
  section 2.

## 4. Ce que nous avons décidé, et pourquoi

J'ai choisi l'option D, pour quatre raisons :

1. **La sécurité d'abord.** La longueur est comparée à la borne avant toute allocation. Ensuite, je n'alloue jamais
   plus que la borne du sens de la trame : 96 Ko au plus pour un client.
2. **La vitesse.** D est la plus rapide sur le plus gros `SUBMIT`, environ 50 fois plus rapide que A face à un client
   qui ment, et aussi rapide que A sur les petites trames.
3. **La simplicité.** `read_frame` rend une `Frame` qui m'appartient. Le client de test et l'hôte distant l'utilisent
   sans se soucier de durée de vie, et il n'y a pas de tampon par connexion à gérer.
4. **Un seul code pour les deux sens.** Seule la borne `max_len` change entre le serveur et le client.

J'ai écarté A parce qu'elle parcourt la mémoire deux fois et remplit 96 Ko de zéros pour un menteur. J'ai écarté B
parce qu'elle est la plus lente sur les petites trames, qui sont les plus fréquentes (`SENSE`, `SENSED`, `DREW`...).
J'ai écarté C, même si elle est la plus rapide : elle gagne environ 50 ns par petite trame, ce qui ne se voit pas à
côté du réseau, et elle oblige à utiliser chaque charge utile avant de lire la suivante.

Deux autres choix faits ici :

- Je lis l'en-tête **en entier** avant de vérifier le type. Une trame coupée dans son en-tête ferme donc toujours la
  connexion sans `ERROR`, même si son type était faux.
- `write_frame` ne vérifie pas la borne. Le client de test peut ainsi envoyer une trame trop longue exprès, pour
  vérifier que mon serveur la refuse.

Le défaut que j'accepte : un client qui annonce 98 307 octets puis se tait fait réserver 96 Ko jusqu'à ce qu'il
coupe. Avec un serveur qui traite une connexion à la fois, c'est borné.

## 5. Ce qui nous ferait changer d'avis

- Si le serveur devient concurrent (bonus, D-013) et qu'une mesure montre que les allocations par trame comptent :
  je passerais à C, un tampon par connexion.
- Si la v2 de la spec change la taille maximale d'un `.pbc` : `MAX_CLIENT_LEN` doit suivre. Quand le chargeur sera
  mergé, je remplacerai `98_307` par `pbc::MAX_FILE_LEN`, pour que ce changement ne se fasse qu'à un endroit.
- Si le fuzzing (D-016) trouve une entrée qui fait paniquer `read_frame`, ou qui la fait allouer plus que la borne :
  ce serait la preuve d'un trou dans ma vérification, et je revois la méthode.

## Complément du 2026-12-29 (relecture de la PR #4, murx) : une trame, une écriture

L'option D ne change pas : elle porte sur la lecture. La relecture a trouvé un défaut dans l'**écriture**.

`write_frame` faisait deux `write_all` : l'en-tête, puis la charge utile. Sur un `TcpStream`, le second petit envoi
attend l'accusé de réception du premier (algorithme de Nagle), et le client retarde cet accusé d'environ 40 ms.
Nos mesures de la section 2 lisaient depuis la mémoire, sans réseau : elles ne pouvaient pas le montrer.

| 100 allers-retours `RAND` sur TCP local | Temps    |
|-----------------------------------------|----------|
| deux écritures                          | 4 073 ms |
| deux écritures, `set_nodelay(true)`     | 1,6 ms   |
| une écriture (`BufWriter`)              | 1,1 ms   |

L'assistant IA a trouvé ce défaut en relisant la PR, l'a mesuré, puis a proposé la correction : assembler la trame
dans un tampon et l'écrire en une fois. `set_nodelay` marche aussi, mais chaque appelant devrait y penser (serveur,
client de test). Le prix : une copie de la charge utile, 4 Mo au plus.

Test ajouté, qui échouait avant la correction : `a_frame_goes_out_in_a_single_write`.
