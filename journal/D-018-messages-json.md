# D-018 - Messages JSON : une structure par message

| Champ    | Valeur                          |
|----------|---------------------------------|
| Id       | D-018                           |
| Date     | 2026-12-28                      |
| Auteurs  | Ilia                            |
| Statut   | proposée                        |
| Commits  | 55e654b                         |

**Décision :** j'ai choisi l'option A : une structure Rust par message, lue et écrite par `serde`. Un champ inconnu
est ignoré, et les valeurs qui ont leur propre code d'erreur restent lisibles, pour que le serveur réponde le bon code.

## 1. Contexte

12 des 13 messages (K.3) portent du JSON. Seul `SUBMIT` porte des octets bruts (le fichier `.pbc`). Je dois
transformer ce JSON en valeurs Rust, et l'inverse.

Le piège : une erreur dans un message ne donne pas toujours le même code (K.8).

| Ce qui ne va pas                                  | Code attendu |
|---------------------------------------------------|--------------|
| JSON invalide, champ manquant ou du mauvais type  | `bad_frame`  |
| session mal formée (K.4)                          | `bad_frame`  |
| `SENSED` avec `value` et `fault` à la fois        | `bad_frame`  |
| `mem` n'a pas 256 valeurs                         | `bad_memory` |
| `budget` hors de `1..=65535`                      | `bad_budget` |
| `proto` différent de `1`                          | `bad_proto`  |

Donc ma lecture ne doit pas refuser un `budget` de `0`. Sinon je réponds `bad_frame` au lieu de `bad_budget`, et un
test caché échoue.

Autre point : le jour de l'interopérabilité, les clients des autres groupes peuvent écrire les champs dans un autre
ordre, ou en ajouter.

## 2. Options envisagées

**A - Une structure par message, champs inconnus ignorés.** `serde` remplit la structure et vérifie les types tout
seul.

**B - Comme A, mais champs inconnus refusés** (`deny_unknown_fields`).

**C - Lire un arbre JSON** (`serde_json::Value`), puis chaque champ à la main.

**D - Écrire mon propre lecteur JSON.**

| Critère                                   | A              | B                     | C                    | D           |
|-------------------------------------------|----------------|-----------------------|----------------------|-------------|
| Un client ajoute un champ en plus         | accepté        | refusé                | accepté              | à écrire    |
| Vérifier les types                        | automatique    | automatique           | à la main            | à la main   |
| `budget` de `0` lisible (`bad_budget`)    | oui            | oui                   | oui                  | à écrire    |
| Quantité de code                          | petite         | petite                | moyenne              | grande      |
| Performance (mesurée)                     | la plus rapide | comme A (non mesurée) | 2 fois plus lente    | non mesurée |
| **Retenue**                               | **oui**        | non                   | non                  | non         |

### Performance mesurée

A et C ont été mesurées avec un petit programme temporaire, hors du dépôt (`--release`, meilleur temps sur 5 séries,
i9-13900H, WSL).

| Opération                              | A        | C         |
|----------------------------------------|----------|-----------|
| lire un `EXEC` (256 valeurs)           | ~7,5 µs  | ~13,8 µs  |
| écrire un `RESULT` (trace de 10)       | ~5,4 µs  | ~10,1 µs  |
| écrire un `RESULT` (trace de 65 535)   | ~1,2 ms  | ~2,1 ms   |

Pourquoi : A remplit directement la structure. C construit d'abord un arbre, avec une allocation par valeur, puis
recopie chaque valeur.

## 3. Ce que l'assistant IA a proposé

L'assistant a écrit `crates/exec/src/message.rs`, ses 16 tests, le programme de mesure et cette fiche (un premier
jet, puis cette version plus simple, à ma demande). Ses idées principales :

- `Message` : une variante par type de message, avec `to_frame()` et `from_frame()` ;
- `SessionId` : un type qui ne peut contenir qu'une session valide, donc une session mal formée est refusée dès la
  lecture (`bad_frame`) ;
- `budget` et `mem` lus sans limite (un `i64` et une liste), pour que le serveur réponde `bad_budget` ou
  `bad_memory` ;
- `ErrorCode` : les 8 codes de K.8, avec `closes_connection()` (seuls `too_many_sessions` et `no_such_session`
  gardent la connexion ouverte) ;
- de petites structures privées pour écrire les fautes et les actions par leur nom (`"OutOfGas"`, `"MOVE"`), car le
  crate `vm` n'utilise pas `serde`.

Ce qu'il a décidé seul, car la spec ne dit rien : un `budget` qui n'est pas un entier, comme `1.5`, donne
`bad_frame`.

Ce qu'il a corrigé lui-même : un test qui visait le mauvais exemple (indice 14 au lieu de 13), et la version de la
spec écrite en dur dans un test, remplacée par une valeur neutre (la vraie n'existe que dans `pbc::SPEC_VERSION`).

**Ce qui m'a convaincu de garder sa proposition :** le test `exec_keeps_memory_and_budget_for_the_server_to_check`
montre qu'un `budget` de `0` et une mémoire de 3 valeurs se lisent bien : je pourrai répondre le bon code. Le type
`SessionId` m'évite de revérifier la session ailleurs. Et la mesure montre que la solution la plus simple est aussi
la plus rapide.

Vérifié :

- 16 tests : l'aller-retour des 13 messages, le JSON exact de la spec, les champs manquants, mal typés ou inconnus,
  les règles de session, `SENSED`, les codes d'erreur ;
- `cargo fmt`, `cargo clippy -D warnings` et `cargo test --workspace` passent ;
- la mesure de A contre C (section 2).

## 4. Ce que nous avons décidé, et pourquoi

J'ai choisi A, pour quatre raisons :

1. **Les bons codes d'erreur.** Ce qui est mal formé est refusé dès la lecture (`bad_frame`). `proto`, `mem` et
   `budget` restent lisibles, donc mon serveur peut répondre `bad_proto`, `bad_memory` ou `bad_budget`.
2. **L'interopérabilité.** Un client qui ajoute un champ, ou qui change leur ordre, n'est pas refusé.
3. **La simplicité.** Une structure par message, et `serde` vérifie les types à ma place.
4. **La vitesse.** Environ 2 fois plus rapide que C.

J'écarte B : elle refuserait un client qui ajoute un champ sans danger, pour aucun gain. J'écarte C : plus lente, et
chaque vérification est à écrire à la main. J'écarte D : `serde` est autorisé, écrire tout un lecteur JSON ne
rapporte rien.

Le défaut que j'accepte : un champ facultatif mal écrit (`"clinet"` au lieu de `"client"`) est ignoré sans
prévenir. Et un `budget` de `1.5` donne `bad_frame`, pas `bad_budget`.

## 5. Ce qui nous ferait changer d'avis

- Un test caché ou un autre groupe attend un autre code (par exemple `bad_budget` pour `1.5`, ou un refus des
  champs inconnus) : je change la règle de ce champ seulement, en gardant les structures.
- Écrire un gros `RESULT` (~1 ms) ralentit le serveur : j'écris ce JSON à la main (ce ne sont que des nombres) et je
  garde `serde` pour la lecture.
- La spec ajoute un message : j'ajoute une variante, et le compilateur me montre chaque endroit à compléter.

## Complément du 2026-12-29 (relecture de la PR #5, murx) : objets seulement, budgets énormes

L'option A ne change pas. L'assistant IA, en relisant la PR, a trouvé deux cas où `serde` ne suit pas la spec :

- **Un tableau était accepté comme message.** `serde` sait remplir une structure depuis un tableau : `[5]` était lu
  comme un `DREW`, `[]` comme un `RAND`. K.3 décrit des objets : tout le reste donne maintenant `bad_frame`.
- **Un `budget` ou un `proto` trop grand pour un `i64` donnait `bad_frame`.** C'est un entier hors bornes, donc
  `bad_budget` ou `bad_proto` (K.8). Il est ramené à `i64::MAX` ou `i64::MIN`, et le serveur le refuse avec le bon
  code. `1.5` donne toujours `bad_frame`, comme décidé en section 3.

Tests ajoutés, qui échouaient avant la correction : `refuses_a_payload_that_is_not_an_object` et
`numbers_too_big_for_an_i64_stay_out_of_range`.
