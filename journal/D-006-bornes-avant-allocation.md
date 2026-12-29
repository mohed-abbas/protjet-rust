# D-006 - Chargeur : vérifier chaque taille avant d'allouer

| Champ    | Valeur                          |
|----------|---------------------------------|
| Id       | D-006                           |
| Date     | 2026-12-02                      |
| Auteurs  | Ilia                            |
| Statut   | proposée                        |
| Commits  | 36c508f                         |

**Décision :** j'ai choisi l'option A. Mon chargeur calcule d'abord toutes les tailles annoncées par l'en-tête et
les compare à la vraie taille du fichier. Il n'alloue qu'après, une seule fois, à la taille exacte. C'est aussi
l'option la plus rapide : 1,1 à 2 fois plus rapide que B sur un fichier valide, environ 500 fois sur un fichier
tronqué.

## 1. Contexte

`pbc::load` est la porte d'entrée du projet. Il reçoit n'importe quels octets : un fichier du jury, le `SUBMIT` d'un
client inconnu (K.3), une entrée de fuzzing. C'est aussi la première chose que le jury teste.

La spec m'impose deux règles :

- A.2 : le chargement ne doit jamais paniquer, allouer sans limite, ni lire hors du fichier ;
- A.1 : le fichier doit faire **exactement** la taille annoncée. Un octet en moins ou en trop est une erreur.

Le piège que je voulais éviter : c'est l'en-tête lui-même qui annonce les tailles (`const_count`, `code_len`). Un
fichier de 12 octets peut annoncer 4095 constantes et 4 Go de code. Si je réserve la mémoire d'après ces champs sans
vérifier, c'est l'auteur du fichier qui décide combien de mémoire mon serveur réserve.

Plus gros fichier valide : `8 + 8 × 4095 + 4 + 65535 = 98 307` octets.

## 2. Options envisagées

J'ai comparé trois façons de faire.

**Option A - Calculer d'abord, allouer ensuite.** On lit les champs, on calcule la taille totale attendue et on la
compare à `bytes.len()`. Si tout est bon, on alloue une fois, à la bonne taille.

**Option B - Lire comme un flux** (`std::io::Cursor` + `read_exact`). On lit champ par champ et on range les
constantes au fur et à mesure.

**Option C - Une seule borne.** On refuse tout fichier de plus de 98 307 octets, puis on lit sans autre précaution.

| Critère                                          | A : calculer puis allouer | B : flux                            | C : borne seule               |
|--------------------------------------------------|---------------------------|-------------------------------------|-------------------------------|
| Alloue avant de savoir si le fichier est complet | non                       | oui (jusqu'à 32 Ko de constantes)   | oui                           |
| Détecte un octet manquant ou en trop             | oui, une comparaison      | oui, avec une vérification à la fin | non, pas à elle seule         |
| Risque de `panic` sur un fichier tronqué         | non (`.get` partout)      | non (`read_exact` rend une erreur)  | oui, rien ne vérifie chaque partie |
| Respecte A.2 à elle seule                        | oui                       | oui                                 | non                           |
| Lisibilité du code                               | positions calculées       | la plus linéaire                    | la plus courte, mais incomplète |
| Performance (mesurée, voir ci-dessous)           | **la plus rapide**        | 1,1 à 2 fois plus lente (valide), 500 fois (tronqué) | non mesurée : ne respecte pas A.2 |
| **Retenue**                                      | **oui**                   | non                                 | non                           |

### Performance mesurée

A (le vrai `pbc::load`) et B (une version en flux écrite pour l'occasion) ont été chronométrées avec un petit
programme temporaire, hors du dépôt : compilation `--release`, meilleur temps sur 5 séries, 3 lancements
(i9-13900H, WSL, Rust 1.98.1). Les deux options donnent le même résultat sur chaque fichier testé.

| Fichier                                            | A          | B          | B est plus lente de |
|----------------------------------------------------|------------|------------|---------------------|
| petit fichier valide (2 constantes, 4 octets)      | 20-22 ns   | 25-28 ns   | 1,1 à 1,4 fois      |
| fichier valide moyen (20 constantes, 500 octets)   | 27-28 ns   | 47-54 ns   | 1,7 à 2 fois        |
| plus gros fichier valide (98 307 octets)           | 3,1-3,6 µs | 3,9-4,3 µs | 1,2 à 1,3 fois      |
| plus gros fichier, moins 1 octet (tronqué)         | 5-6 ns     | 2,7-3,3 µs | environ 500 fois    |
| en-tête qui annonce 4095 constantes, 13 octets     | 6 ns       | 15-19 ns   | environ 3 fois      |

Pourquoi :

- **Fichier valide** : B passe par `read_exact` pour chaque constante, et `vec![0; code_len]` remplit le code de
  zéros avant de le recopier. A lit les constantes directement et copie le code une seule fois (`to_vec`).
- **Fichier tronqué** : B alloue 32 Ko de constantes et 64 Ko de code, et lit tout, avant de voir qu'il manque un
  octet. A le voit avec une seule comparaison et s'arrête sans rien allouer.
- **En-tête qui ment** (4095 constantes annoncées, aucune présente) : B réserve déjà 32 Ko avant d'échouer, A non.

Ces temps sont petits dans l'absolu : `load` tourne une fois par `SUBMIT`, pas dans la boucle d'exécution. Ce qui
compte pour moi, ce sont les fichiers piégés : un client qui en envoie en boucle ne fait presque rien travailler mon
serveur.

## 3. Ce que l'assistant IA a proposé

L'assistant m'a proposé l'option A. Il a écrit `crates/pbc/src/load.rs`, ses tests et le premier jet de cette fiche :

- une petite fonction `field::<N>(bytes, start)` qui lit `N` octets, ou renvoie `Truncated` s'ils manquent ;
- les champs vérifiés dans l'ordre du fichier, puis la taille exacte : `Truncated` si trop court, `TrailingBytes` si
  trop long ;
- `pbc::MAX_FILE_LEN = 98 307`, que le serveur pourra réutiliser pour limiter une trame client (K.2).

Il a aussi mesuré A contre B avec un programme temporaire, hors du dépôt (résultats en section 2).

Ce qu'il a lui-même corrigé ou écarté en cours de route :

- Il voulait d'abord lire `code_len` avec `u16::try_from`, car 65535 vaut `u16::MAX`, puis l'a écarté : si la v2
  change la limite, le code casse sans prévenir. Le code compare à `MAX_CODE_LEN`.
- Il a vu que la CI ne télécharge pas `palestre-spec/` : les octets des cas 001 à 003 sont recopiés dans les tests.

Ce qui m'a convaincu de garder sa proposition :

- Chaque lecture passe par `.get(...)`, jamais par `[...]` : le code ne peut pas lire hors du fichier, donc pas de
  `panic` possible à cet endroit.
- Le test « chaque préfixe d'un fichier valide est refusé » essaie **toutes** les coupures possibles, pas seulement
  quelques-unes choisies à la main.
- L'abandon de `u16::try_from` va dans mon sens : une v2 de la spec sera dévoilée à la soutenance, et je veux qu'un
  changement de limite ne touche qu'une constante.

Un effet de la lecture champ par champ, que j'accepte : `PB` (2 octets) donne `Truncated`, `XXXX` (4 octets) donne
`BadMagic`. Pour la spec, les deux sont `BadHeader` : aucun effet sur la conformité.

Vérifié :

- 15 tests unitaires : chaque champ faux, chaque préfixe d'un fichier valide, des octets en trop, le plus gros fichier
  valide, les cas 001 à 003 ;
- les 65 programmes du corpus, avec un test temporaire non commité : les 3 cas `header` sont refusés, les 62 autres
  se chargent ;
- la performance de A contre B, avec un programme de mesure temporaire non commité (pas de `criterion` dans le dépôt
  pour l'instant) : résultats dans la section 2.

## 4. Ce que nous avons décidé, et pourquoi

J'ai choisi l'option A, pour quatre raisons :

1. **La sécurité d'abord.** Le fichier est déjà en mémoire : la seule question est ce que j'alloue **en plus**. Avec
   A, je n'alloue jamais plus que la taille du fichier, et seulement quand je sais qu'il est complet. Un en-tête qui
   ment ne peut pas me faire réserver de mémoire.
2. **Une règle A.1 simple à vérifier.** « Ni octet manquant, ni octet en trop » devient une seule comparaison entre
   la taille calculée et `bytes.len()`. Avec B, il faut penser à ajouter cette vérification à la fin.
3. **La vitesse.** A est la plus rapide des options qui respectent A.2. Sur un fichier valide, la différence est
   petite. Sur un fichier tronqué, A est environ 500 fois plus rapide.
4. **La v2 de la spec.** Les limites viennent de `MAX_CONSTANTS` et `MAX_CODE_LEN`. Si la v2 les change, je ne
   modifie qu'un endroit.

J'ai écarté B parce qu'elle alloue avant de savoir si le fichier est complet, même si son code se lit plus
facilement. J'ai écarté C parce qu'une borne seule ne suffit pas : un petit fichier qui ment sur ses tailles passe
la borne.

Le prix à payer : les positions des champs (`code_len_at`, `code_at`) sont calculées à la main, ce qui demande plus
d'attention à la relecture. C'est pour ça que les tests essaient chaque préfixe et le plus gros fichier valide.

## 5. Ce qui nous ferait changer d'avis

- Si la v2 de la spec ajoute d'autres parties de taille variable (par exemple une table de noms) : calculer chaque
  position à la main deviendrait difficile à relire. Je passerais à un petit lecteur en flux (B), en gardant ma
  règle : ne rien allouer avant d'avoir vérifié la taille totale.
- Si le fuzzing (D-016) trouve une entrée qui fait paniquer `load`, ou qui le fait allouer plus que la taille du
  fichier : ce serait la preuve que ma vérification a un trou, et je revois la méthode.
