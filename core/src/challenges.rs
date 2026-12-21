//! `challenges.rs` — Interactive Offline Coding Challenges for Khan Academy CS, Web & SQL.
//!
//! Provides human-crafted (`CC-BY-SA-4.0`) multi-step programming challenges paired directly
//! with:
//!   - All 15 topics across all 5 units of `ka-computer-science` (`javascript` & `pjs_canvas`)
//!   - All 4 units of `ka-html-css-web` (`html_css`)
//!   - All 4 units of `ka-sql-databases` (`sql` with offline `seed_sql` datasets)
//!
//! Challenges are written to `<lesson_dir>/challenge.json` during outline materialization
//! and automatically backfilled when opening previously shelved courses so existing learners
//! immediately unlock every interactive coding challenge offline.

use crate::spec::{CourseManifest, LessonAsset};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChallengeTestStep {
    pub id: String,
    pub description: String,
    /// JavaScript boolean expression evaluated inside the sandboxed challenge iframe.
    pub test_expr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CodingChallenge {
    pub id: String,
    pub title: String,
    /// `"javascript"` | `"pjs_canvas"` | `"html_css"` | `"sql"`
    pub language: String,
    pub instructions_md: String,
    pub starter_code: String,
    pub solution_code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_sql: Option<String>,
    #[serde(default)]
    pub hints: Vec<String>,
    pub steps: Vec<ChallengeTestStep>,
    #[serde(default)]
    pub concepts: Vec<String>,
}

fn step(id: &str, description: &str, test_expr: &str) -> ChallengeTestStep {
    ChallengeTestStep {
        id: id.to_string(),
        description: description.to_string(),
        test_expr: test_expr.to_string(),
    }
}

/// Return the built-in offline coding challenge matching `(course_id, module_id, lesson_id)`.
pub fn builtin_challenge_for_topic(
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
) -> Option<CodingChallenge> {
    match (course_id, module_id, lesson_id) {
        // ===================================================================
        // ka-computer-science — Unit 1: Information & Binary
        // ===================================================================
        ("ka-computer-science", "u1-binary-info", "t1-bits") => Some(CodingChallenge {
            id: "ka-cs-u1-t1-bits".to_string(),
            title: "Challenge: Binary-to-Decimal Converter".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Write a function `binaryToDecimal(bits)` that converts a binary string like `\"1011\"` into its base-10 integer value (`11`) using powers of 2.\n\n- Walk through the string from right to left (or double an accumulator from left to right).\n- Log your result for `\"11010\"` using `console.log(...)`.".to_string(),
            starter_code: "function binaryToDecimal(bits) {\n  let total = 0;\n  // Loop through each character in `bits` and accumulate powers of 2\n  \n  return total;\n}\n\nconsole.log(binaryToDecimal(\"1011\"));\nconsole.log(binaryToDecimal(\"11010\"));\n".to_string(),
            solution_code: "function binaryToDecimal(bits) {\n  let total = 0;\n  for (let i = 0; i < bits.length; i++) {\n    total = total * 2 + (bits[i] === '1' ? 1 : 0);\n  }\n  return total;\n}\n\nconsole.log(binaryToDecimal(\"1011\"));\nconsole.log(binaryToDecimal(\"11010\"));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Each step to the left multiplies a bit's place value by 2: `total = total * 2 + Number(bits[i])`.".to_string(),
                "Check edge cases: `\"0\"` should return `0`, and `\"11111111\"` (one full byte of 1s) should return `255`.".to_string(),
            ],
            steps: vec![
                step("fn-exists", "Define a function named binaryToDecimal", "typeof binaryToDecimal === 'function'"),
                step("basic", "Convert '1011' to 11 and '0' to 0", "binaryToDecimal('1011') === 11 && binaryToDecimal('0') === 0"),
                step("byte", "Convert full byte '11111111' to 255 and '11010' to 26", "binaryToDecimal('11111111') === 255 && binaryToDecimal('11010') === 26"),
            ],
            concepts: vec!["cs_binary_info".to_string()],
        }),
        ("ka-computer-science", "u1-binary-info", "t2-text-images") => Some(CodingChallenge {
            id: "ka-cs-u1-t2-rgb-grid".to_string(),
            title: "Challenge: RGB Pixel Grid".to_string(),
            language: "pjs_canvas".to_string(),
            instructions_md: "Images store every pixel as `(R, G, B)` brightness numbers from `0` to `255`.\n\n1. Paint a dark cosmic canvas with `background(18, 12, 36)`.\n2. Draw at least **4** colored pixel squares using `fill(r, g, b)` and `rect(x, y, w, h)` to form a tiny 2×2 sprite (use at least **2** distinct `fill` colors).".to_string(),
            starter_code: "background(18, 12, 36);\nnoStroke();\n\n// Pixel (0, 0) — electric cyan\nfill(23, 232, 226);\nrect(100, 100, 100, 100);\n\n// Add 3 more pixel squares with fill(...) and rect(...)\n".to_string(),
            solution_code: "background(18, 12, 36);\nnoStroke();\n\nfill(23, 232, 226);\nrect(100, 100, 100, 100);\n\nfill(244, 46, 177);\nrect(200, 100, 100, 100);\n\nfill(244, 46, 177);\nrect(100, 200, 100, 100);\n\nfill(23, 232, 226);\nrect(200, 200, 100, 100);\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Place the four 100×100 pixel squares at `(100,100)`, `(200,100)`, `(100,200)`, and `(200,200)`.".to_string(),
                "Call `fill(r, g, b)` before each `rect(...)` to switch the pixel's RGB color.".to_string(),
            ],
            steps: vec![
                step("bg", "Set the canvas background color with background()", "__drawCalls.some(c => c.fn === 'background')"),
                step("four-pixels", "Draw at least 4 pixel rectangles with rect()", "__drawCalls.filter(c => c.fn === 'rect').length >= 4"),
                step("two-colors", "Use at least 2 distinct RGB fill colors", "new Set(__drawCalls.filter(c => c.fn === 'fill').map(c => c.args.join(','))).size >= 2"),
            ],
            concepts: vec!["cs_binary_info".to_string()],
        }),
        ("ka-computer-science", "u1-binary-info", "t3-compression") => Some(CodingChallenge {
            id: "ka-cs-u1-t3-rle".to_string(),
            title: "Challenge: Run-Length Encoding".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Lossless **Run-Length Encoding (RLE)** compresses repeated symbols into `<count><symbol>` pairs. For example, `\"AAAABBBCC\"` becomes `\"4A3B2C\"`.\n\nImplement `encodeRLE(text)` so it returns `\"\"` for empty input and encodes every consecutive run.".to_string(),
            starter_code: "function encodeRLE(text) {\n  if (!text) return \"\";\n  let out = \"\";\n  // Count consecutive matching characters\n  \n  return out;\n}\n\nconsole.log(encodeRLE(\"AAAABBBCC\"));\n".to_string(),
            solution_code: "function encodeRLE(text) {\n  if (!text) return \"\";\n  let out = \"\";\n  let count = 1;\n  for (let i = 1; i <= text.length; i++) {\n    if (text[i] === text[i - 1]) {\n      count++;\n    } else {\n      out += count + text[i - 1];\n      count = 1;\n    }\n  }\n  return out;\n}\n\nconsole.log(encodeRLE(\"AAAABBBCC\"));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Start `count = 1` and compare `text[i]` to `text[i - 1]` up to `i <= text.length` so the final run is flushed cleanly.".to_string(),
                "When the character changes, append `count + text[i - 1]` to `out` and reset `count = 1`.".to_string(),
            ],
            steps: vec![
                step("fn-exists", "Define encodeRLE(text)", "typeof encodeRLE === 'function'"),
                step("empty", "Handle empty string cleanly", "encodeRLE('') === ''"),
                step("compress", "Compress 'AAAABBBCC' to '4A3B2C' and 'WWWWX' to '4W1X'", "encodeRLE('AAAABBBCC') === '4A3B2C' && encodeRLE('WWWWX') === '4W1X'"),
            ],
            concepts: vec!["cs_binary_info".to_string()],
        }),

        // ===================================================================
        // ka-computer-science — Unit 2: Programming Fundamentals (ProcessingJS)
        // ===================================================================
        ("ka-computer-science", "u2-programming", "t1-variables") => Some(CodingChallenge {
            id: "ka-cs-u2-t1-vars-face".to_string(),
            title: "Challenge: Proportional Robot Face".to_string(),
            language: "pjs_canvas".to_string(),
            instructions_md: "Use variables so moving `x`, `y`, or changing `faceSize` keeps the entire robot face aligned together!\n\n- Keep `x`, `y`, and `faceSize` defined as variables.\n- Draw a head (`rect` or `ellipse`), two eyes (`ellipse`), and a mouth (`rect` or `line` or `arc`) positioned relative to `x` and `y`.".to_string(),
            starter_code: "background(22, 16, 44);\n\nlet x = 200;\nlet y = 200;\nlet faceSize = 180;\n\n// Head\nfill(60, 72, 110);\nrect(x - faceSize / 2, y - faceSize / 2, faceSize, faceSize);\n\n// Draw two eyes and a mouth relative to x, y, and faceSize!\n".to_string(),
            solution_code: "background(22, 16, 44);\n\nlet x = 200;\nlet y = 200;\nlet faceSize = 180;\n\nfill(60, 72, 110);\nrect(x - faceSize / 2, y - faceSize / 2, faceSize, faceSize);\n\nlet eyeOffset = faceSize * 0.22;\nlet eyeSize = faceSize * 0.16;\nfill(23, 232, 226);\nellipse(x - eyeOffset, y - eyeSize, eyeSize, eyeSize);\nellipse(x + eyeOffset, y - eyeSize, eyeSize, eyeSize);\n\nfill(244, 46, 177);\nrect(x - faceSize * 0.25, y + faceSize * 0.15, faceSize * 0.5, faceSize * 0.1);\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Place the left eye at `x - faceSize * 0.22` and the right eye at `x + faceSize * 0.22`.".to_string(),
                "Use `ellipse(...)` for the eyes and a `rect(...)` or `line(...)` lower down (`y + faceSize * 0.15`) for the mouth.".to_string(),
            ],
            steps: vec![
                step("vars", "Keep numeric variables x, y, and faceSize", "typeof x === 'number' && typeof y === 'number' && typeof faceSize === 'number' && faceSize > 40"),
                step("eyes", "Draw at least 2 ellipses for the eyes", "__drawCalls.filter(c => c.fn === 'ellipse').length >= 2"),
                step("parts", "Draw at least 4 total shapes (head, eyes, mouth)", "__drawCalls.filter(c => ['rect','ellipse','line','arc','triangle'].includes(c.fn)).length >= 4"),
            ],
            concepts: vec!["cs_programming".to_string()],
        }),
        ("ka-computer-science", "u2-programming", "t2-logic-loops") => Some(CodingChallenge {
            id: "ka-cs-u2-t2-loops".to_string(),
            title: "Challenge: Starfield Loop & Conditionals".to_string(),
            language: "pjs_canvas".to_string(),
            instructions_md: "Instead of copying and pasting `ellipse(...)` a dozen times, use a **`for` loop** to scatter at least **12** stars across the night sky, and use an **`if` statement** to highlight every 3rd star in hot pink while the rest glow cyan.".to_string(),
            starter_code: "background(15, 10, 32);\nnoStroke();\n\n// Write a for loop that draws 12+ stars with ellipse()\n// Use an if/else statement to alternate fill colors!\nfor (let i = 0; i < 5; i++) {\n  let sx = 40 + i * 30;\n  let sy = 80;\n  fill(23, 232, 226);\n  ellipse(sx, sy, 12, 12);\n}\n".to_string(),
            solution_code: "background(15, 10, 32);\nnoStroke();\n\nfor (let i = 0; i < 16; i++) {\n  let col = i % 4;\n  let row = Math.floor(i / 4);\n  let sx = 60 + col * 90;\n  let sy = 60 + row * 90;\n  if (i % 3 === 0) {\n    fill(244, 46, 177);\n    ellipse(sx, sy, 18, 18);\n  } else {\n    fill(23, 232, 226);\n    ellipse(sx, sy, 10, 10);\n  }\n}\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Increase the loop limit to `12` or `16` and wrap positions onto rows using `i % 4` and `Math.floor(i / 4)`.".to_string(),
                "Use `if (i % 3 === 0)` to switch `fill(244, 46, 177)` for every third star.".to_string(),
            ],
            steps: vec![
                step("loop", "Draw at least 12 stars with ellipse()", "__drawCalls.filter(c => c.fn === 'ellipse').length >= 12"),
                step("colors", "Use an if/else branch so at least 2 fill colors appear", "new Set(__drawCalls.filter(c => c.fn === 'fill').map(c => c.args.join(','))).size >= 2"),
            ],
            concepts: vec!["cs_programming".to_string()],
        }),
        ("ka-computer-science", "u2-programming", "t3-functions") => Some(CodingChallenge {
            id: "ka-cs-u2-t3-functions".to_string(),
            title: "Challenge: Reusable Lantern Function & Array".to_string(),
            language: "pjs_canvas".to_string(),
            instructions_md: "Functions bundle reusable drawing logic so you can build entire scenes cleanly.\n\n1. Create a function `drawLantern(x, y, size)` that draws a glowing lantern.\n2. Store at least **3** lantern positions in an array (e.g. `lanternX`).\n3. Loop through the array and call `drawLantern(...)` for each position.".to_string(),
            starter_code: "background(18, 12, 38);\n\nlet lanternX = [90, 200, 310];\n\nfunction drawLantern(x, y, size) {\n  // Draw a cap, glowing body, and warm center using x, y, and size\n  fill(23, 232, 226);\n  ellipse(x, y, size, size);\n}\n\n// Loop through lanternX and call drawLantern for each entry\n".to_string(),
            solution_code: "background(18, 12, 38);\n\nlet lanternX = [90, 200, 310];\n\nfunction drawLantern(x, y, size) {\n  stroke(120, 140, 180);\n  line(x, 0, x, y - size / 2);\n  noStroke();\n  fill(244, 46, 177);\n  rect(x - size * 0.25, y - size * 0.62, size * 0.5, size * 0.14);\n  fill(23, 232, 226);\n  ellipse(x, y, size, size * 1.15);\n  fill(255, 250, 220);\n  ellipse(x, y, size * 0.45, size * 0.45);\n}\n\nfor (let i = 0; i < lanternX.length; i++) {\n  drawLantern(lanternX[i], 190 + (i % 2) * 35, 56);\n}\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Write `for (let i = 0; i < lanternX.length; i++) { drawLantern(lanternX[i], 200, 56); }`.".to_string(),
                "Try calling `ellipse`, `rect`, and `line` inside `drawLantern` for a crisp hanging lantern.".to_string(),
            ],
            steps: vec![
                step("fn-def", "Define drawLantern(x, y, size)", "typeof drawLantern === 'function'"),
                step("array", "Define lanternX with at least 3 positions", "Array.isArray(lanternX) && lanternX.length >= 3"),
                step("drawn", "Draw at least 3 lanterns on the canvas", "__drawCalls.filter(c => c.fn === 'ellipse' || c.fn === 'rect').length >= 3"),
            ],
            concepts: vec!["cs_programming".to_string()],
        }),

        // ===================================================================
        // ka-computer-science — Unit 3: Algorithms & Complexity
        // ===================================================================
        ("ka-computer-science", "u3-algorithms", "t1-search") => Some(CodingChallenge {
            id: "ka-cs-u3-t1-binary-search".to_string(),
            title: "Challenge: Binary Search".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Implement **binary search** in `doSearch(array, targetValue)` to locate a value in a sorted array in `O(log n)` steps.\n\n- Maintain `min` and `max` indices.\n- Compute `guess = Math.floor((min + max) / 2)`.\n- Return the index when `array[guess] === targetValue`, or `-1` if not found.".to_string(),
            starter_code: "function doSearch(array, targetValue) {\n  let min = 0;\n  let max = array.length - 1;\n  // Loop while max >= min and narrow the search window\n  \n  return -1;\n}\n\nconst primes = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];\nconsole.log(\"Found 23 at index:\", doSearch(primes, 23));\n".to_string(),
            solution_code: "function doSearch(array, targetValue) {\n  let min = 0;\n  let max = array.length - 1;\n  while (max >= min) {\n    const guess = Math.floor((min + max) / 2);\n    if (array[guess] === targetValue) {\n      return guess;\n    } else if (array[guess] < targetValue) {\n      min = guess + 1;\n    } else {\n      max = guess - 1;\n    }\n  }\n  return -1;\n}\n\nconst primes = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];\nconsole.log(\"Found 23 at index:\", doSearch(primes, 23));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "If `array[guess] < targetValue`, move `min = guess + 1`.".to_string(),
                "Otherwise move `max = guess - 1`. If the loop finishes without a match, return `-1`.".to_string(),
            ],
            steps: vec![
                step("fn-exists", "Define doSearch(array, targetValue)", "typeof doSearch === 'function'"),
                step("found", "Find existing values accurately", "doSearch([2,3,5,7,11,13,17,19,23,29], 23) === 8 && doSearch([2,3,5,7,11], 2) === 0"),
                step("missing", "Return -1 when target is absent", "doSearch([2,3,5,7,11,13], 10) === -1 && doSearch([], 5) === -1"),
            ],
            concepts: vec!["cs_algorithms".to_string()],
        }),
        ("ka-computer-science", "u3-algorithms", "t2-sorting") => Some(CodingChallenge {
            id: "ka-cs-u3-t2-selection-sort".to_string(),
            title: "Challenge: Selection Sort".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Build **selection sort** from its three classic building blocks:\n1. `swap(array, i, j)` — exchanges two elements in place.\n2. `indexOfMinimum(array, startIndex)` — finds the smallest element at or after `startIndex`.\n3. `selectionSort(array)` — sorts the array in ascending order and returns it.".to_string(),
            starter_code: "function swap(array, firstIndex, secondIndex) {\n  const temp = array[firstIndex];\n  array[firstIndex] = array[secondIndex];\n  array[secondIndex] = temp;\n}\n\nfunction indexOfMinimum(array, startIndex) {\n  let minIndex = startIndex;\n  // Scan remaining elements\n  \n  return minIndex;\n}\n\nfunction selectionSort(array) {\n  // Use indexOfMinimum and swap to sort in place\n  \n  return array;\n}\n\nconsole.log(selectionSort([22, 11, 99, 88, 9, 7, 42]));\n".to_string(),
            solution_code: "function swap(array, firstIndex, secondIndex) {\n  const temp = array[firstIndex];\n  array[firstIndex] = array[secondIndex];\n  array[secondIndex] = temp;\n}\n\nfunction indexOfMinimum(array, startIndex) {\n  let minIndex = startIndex;\n  for (let i = startIndex + 1; i < array.length; i++) {\n    if (array[i] < array[minIndex]) {\n      minIndex = i;\n    }\n  }\n  return minIndex;\n}\n\nfunction selectionSort(array) {\n  for (let i = 0; i < array.length; i++) {\n    const minIdx = indexOfMinimum(array, i);\n    swap(array, i, minIdx);\n  }\n  return array;\n}\n\nconsole.log(selectionSort([22, 11, 99, 88, 9, 7, 42]));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Inside `indexOfMinimum`, update `minIndex = i` whenever `array[i] < array[minIndex]`.".to_string(),
                "In `selectionSort`, loop `i` from `0` to `array.length - 1`, call `indexOfMinimum(array, i)`, then `swap(array, i, minIdx)`.".to_string(),
            ],
            steps: vec![
                step("min-idx", "indexOfMinimum returns correct index", "indexOfMinimum([18, 6, 66, 44, 9, 22, 14], 2) === 4"),
                step("sort-pos", "selectionSort sorts positive numbers", "JSON.stringify(selectionSort([22,11,99,88,9,7,42])) === '[7,9,11,22,42,88,99]'"),
                step("sort-neg", "selectionSort handles negatives and duplicates", "JSON.stringify(selectionSort([3,-2,0,3,-5])) === '[-5,-2,0,3,3]'"),
            ],
            concepts: vec!["cs_algorithms".to_string()],
        }),
        ("ka-computer-science", "u3-algorithms", "t3-graphs") => Some(CodingChallenge {
            id: "ka-cs-u3-t3-bfs".to_string(),
            title: "Challenge: Breadth-First Search Shortest Paths".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Implement **Breadth-First Search** `doBFS(adjList, source)` to return an array of shortest hop distances from `source` to every vertex in an unweighted graph (`null` if unreachable).".to_string(),
            starter_code: "function doBFS(adjList, source) {\n  const distances = adjList.map(() => null);\n  distances[source] = 0;\n  const queue = [source];\n\n  // Pop from the front of the queue and visit unvisited neighbors\n  \n  return distances;\n}\n\nconst graph = [[1], [0, 4, 5], [3, 4, 5], [2, 6], [1, 2], [1, 2, 6], [3, 5], []];\nconsole.log(doBFS(graph, 3));\n".to_string(),
            solution_code: "function doBFS(adjList, source) {\n  const distances = adjList.map(() => null);\n  distances[source] = 0;\n  const queue = [source];\n  while (queue.length > 0) {\n    const u = queue.shift();\n    for (const v of adjList[u]) {\n      if (distances[v] === null) {\n        distances[v] = distances[u] + 1;\n        queue.push(v);\n      }\n    }\n  }\n  return distances;\n}\n\nconst graph = [[1], [0, 4, 5], [3, 4, 5], [2, 6], [1, 2], [1, 2, 6], [3, 5], []];\nconsole.log(doBFS(graph, 3));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Check `if (distances[v] === null)` so every reachable node is visited exactly once at its shortest hop count.".to_string(),
                "Set `distances[v] = distances[u] + 1` and push `v` onto `queue`.".to_string(),
            ],
            steps: vec![
                step("fn-exists", "Define doBFS(adjList, source)", "typeof doBFS === 'function'"),
                step("distances", "Compute exact shortest distances from vertex 3", "JSON.stringify(doBFS([[1],[0,4,5],[3,4,5],[2,6],[1,2],[1,2,6],[3,5],[]], 3)) === '[4,3,1,0,2,2,1,null]'"),
                step("isolated", "Leave unreachable nodes as null", "JSON.stringify(doBFS([[1],[0],[]], 0)) === '[0,1,null]'"),
            ],
            concepts: vec!["cs_algorithms".to_string()],
        }),

        // ===================================================================
        // ka-computer-science — Unit 4: Internet & Networking
        // ===================================================================
        ("ka-computer-science", "u4-internet", "t1-ip-dns") => Some(CodingChallenge {
            id: "ka-cs-u4-t1-dns".to_string(),
            title: "Challenge: Mini DNS Resolver".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Write `resolveDomain(records, name)` that looks up a hostname (case-insensitively) in a DNS record table, follows any `CNAME` aliases up to 5 hops, and returns the final IPv4 address string (or `null` if missing or looping).".to_string(),
            starter_code: "function resolveDomain(records, name) {\n  // Follow A and CNAME records (case-insensitive)\n  \n  return null;\n}\n\nconst dns = {\n  \"learn.loci.example\": { type: \"CNAME\", value: \"library.loci.example\" },\n  \"library.loci.example\": { type: \"A\", value: \"10.0.4.2\" }\n};\nconsole.log(resolveDomain(dns, \"LEARN.LOCI.EXAMPLE\"));\n".to_string(),
            solution_code: "function resolveDomain(records, name) {\n  let current = String(name || '').toLowerCase();\n  for (let hops = 0; hops < 6; hops++) {\n    const rec = records[current];\n    if (!rec) return null;\n    if (rec.type === 'A') return rec.value;\n    if (rec.type === 'CNAME') {\n      current = String(rec.value || '').toLowerCase();\n    } else {\n      return null;\n    }\n  }\n  return null;\n}\n\nconst dns = {\n  \"learn.loci.example\": { type: \"CNAME\", value: \"library.loci.example\" },\n  \"library.loci.example\": { type: \"A\", value: \"10.0.4.2\" }\n};\nconsole.log(resolveDomain(dns, \"LEARN.LOCI.EXAMPLE\"));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Normalize the domain name with `.toLowerCase()` before checking `records[current]`.".to_string(),
                "Cap CNAME hops (e.g. `hops < 6`) so circular aliases safely return `null`.".to_string(),
            ],
            steps: vec![
                step("direct", "Resolve direct A records case-insensitively", "resolveDomain({'a.test':{type:'A',value:'1.2.3.4'}}, 'A.TEST') === '1.2.3.4'"),
                step("cname", "Follow CNAME chains cleanly", "resolveDomain({'www.test':{type:'CNAME',value:'core.test'},'core.test':{type:'A',value:'10.0.0.9'}}, 'www.test') === '10.0.0.9'"),
                step("cycle", "Return null on missing domains or alias loops", "resolveDomain({'x':{type:'CNAME',value:'y'},'y':{type:'CNAME',value:'x'}}, 'x') === null"),
            ],
            concepts: vec!["cs_internet".to_string()],
        }),
        ("ka-computer-science", "u4-internet", "t2-tcp-http") => Some(CodingChallenge {
            id: "ka-cs-u4-t2-tcp".to_string(),
            title: "Challenge: Reassemble TCP Packets".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Packets on the internet can arrive out of order or duplicated! Implement `reassemblePackets(packets)` where each packet is `{ seq, data }`.\n\n- Deduplicate packets with the same `seq`.\n- Sort by ascending `seq`.\n- Return the joined payload string.".to_string(),
            starter_code: "function reassemblePackets(packets) {\n  // Deduplicate by seq, sort ascending, and join .data\n  \n  return \"\";\n}\n\nconst stream = [\n  { seq: 2, data: \"world\" },\n  { seq: 0, data: \"Hello \" },\n  { seq: 2, data: \"world\" },\n  { seq: 1, data: \"TCP \" }\n];\nconsole.log(reassemblePackets(stream));\n".to_string(),
            solution_code: "function reassemblePackets(packets) {\n  const bySeq = new Map();\n  for (const p of packets) {\n    if (!bySeq.has(p.seq)) bySeq.set(p.seq, p.data);\n  }\n  return Array.from(bySeq.keys())\n    .sort((a, b) => a - b)\n    .map((seq) => bySeq.get(seq))\n    .join('');\n}\n\nconst stream = [\n  { seq: 2, data: \"world\" },\n  { seq: 0, data: \"Hello \" },\n  { seq: 2, data: \"world\" },\n  { seq: 1, data: \"TCP \" }\n];\nconsole.log(reassemblePackets(stream));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Use a `Map` keyed by `p.seq` to drop duplicate retransmissions in `O(n)` time.".to_string(),
                "Remember that JavaScript `.sort()` sorts strings unless you pass `(a, b) => a - b`!".to_string(),
            ],
            steps: vec![
                step("reorder", "Reorder out-of-order packets and drop duplicates", "reassemblePackets([{seq:2,data:'!'},{seq:0,data:'Hi'},{seq:1,data:' there'},{seq:0,data:'Hi'}]) === 'Hi there!'"),
                step("numeric-sort", "Sort seq numbers numerically (2 before 10)", "reassemblePackets([{seq:10,data:'B'},{seq:2,data:'A'}]) === 'AB'"),
            ],
            concepts: vec!["cs_internet".to_string()],
        }),
        ("ka-computer-science", "u4-internet", "t3-web-security") => Some(CodingChallenge {
            id: "ka-cs-u4-t3-security".to_string(),
            title: "Challenge: Constant-Time Token Check".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Naive string equality stops at the first mismatched character, leaking timing hints. Implement `constantTimeEqual(a, b)` that compares every character using bitwise XOR (`^`) and returns `true` only if lengths and every character match.".to_string(),
            starter_code: "function constantTimeEqual(a, b) {\n  if (typeof a !== 'string' || typeof b !== 'string') return false;\n  if (a.length !== b.length) return false;\n  let diff = 0;\n  // XOR every charCode into diff without returning early\n  \n  return diff === 0;\n}\n\nconsole.log(constantTimeEqual(\"anamnesis\", \"anamnesis\"));\n".to_string(),
            solution_code: "function constantTimeEqual(a, b) {\n  if (typeof a !== 'string' || typeof b !== 'string') return false;\n  if (a.length !== b.length) return false;\n  let diff = 0;\n  for (let i = 0; i < a.length; i++) {\n    diff |= a.charCodeAt(i) ^ b.charCodeAt(i);\n  }\n  return diff === 0;\n}\n\nconsole.log(constantTimeEqual(\"anamnesis\", \"anamnesis\"));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Inside the loop, write `diff |= a.charCodeAt(i) ^ b.charCodeAt(i);`.".to_string(),
                "Never `return false` inside the loop — inspect `diff === 0` after the loop finishes.".to_string(),
            ],
            steps: vec![
                step("match", "Return true for identical tokens", "constantTimeEqual('secret-key', 'secret-key') === true && constantTimeEqual('', '') === true"),
                step("mismatch", "Return false for different tokens or lengths", "constantTimeEqual('abc', 'abd') === false && constantTimeEqual('ab', 'abc') === false"),
                step("no-early-return", "Use XOR accumulation across characters", "constantTimeEqual.toString().includes('^')"),
            ],
            concepts: vec!["cs_internet".to_string()],
        }),

        // ===================================================================
        // ka-computer-science — Unit 5: Cryptography & Information Theory
        // ===================================================================
        ("ka-computer-science", "u5-crypto", "t1-ciphers") => Some(CodingChallenge {
            id: "ka-cs-u5-t1-caesar".to_string(),
            title: "Challenge: Caesar Shift Cipher".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Write `caesarShift(text, shift)` to shift ASCII letters (`A-Z` and `a-z`) by `shift` positions around the 26-letter alphabet (supporting negative shifts too) while leaving spaces and punctuation unchanged.".to_string(),
            starter_code: "function caesarShift(text, shift) {\n  const s = ((shift % 26) + 26) % 26;\n  let out = \"\";\n  // Shift uppercase (65..90) and lowercase (97..122) letters\n  \n  return out;\n}\n\nconsole.log(caesarShift(\"Hello, Loci!\", 3));\n".to_string(),
            solution_code: "function caesarShift(text, shift) {\n  const s = ((shift % 26) + 26) % 26;\n  let out = \"\";\n  for (let i = 0; i < text.length; i++) {\n    const code = text.charCodeAt(i);\n    if (code >= 65 && code <= 90) {\n      out += String.fromCharCode(((code - 65 + s) % 26) + 65);\n    } else if (code >= 97 && code <= 122) {\n      out += String.fromCharCode(((code - 97 + s) % 26) + 97);\n    } else {\n      out += text[i];\n    }\n  }\n  return out;\n}\n\nconsole.log(caesarShift(\"Hello, Loci!\", 3));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Wrap letters with `((code - base + s) % 26) + base`, where `base` is `65` for `A-Z` and `97` for `a-z`.".to_string(),
                "Keep non-letter characters as `text[i]`.".to_string(),
            ],
            steps: vec![
                step("enc", "Encrypt 'Hello, Loci!' with shift 3", "caesarShift('Hello, Loci!', 3) === 'Khoor, Orfl!'"),
                step("wrap", "Wrap around Z and decode negative shifts", "caesarShift('XYZ xyz', 3) === 'ABC abc' && caesarShift('Khoor, Orfl!', -3) === 'Hello, Loci!'"),
            ],
            concepts: vec!["cs_cryptography".to_string()],
        }),
        ("ka-computer-science", "u5-crypto", "t2-public-key") => Some(CodingChallenge {
            id: "ka-cs-u5-t2-modpow".to_string(),
            title: "Challenge: Modular Exponentiation (Diffie-Hellman)".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Public-key systems like **Diffie-Hellman** and **RSA** rely on fast modular exponentiation: computing `base^exp mod modulus` without overflowing huge integers.\n\nImplement `modPow(base, exp, modulus)` using repeated squaring.".to_string(),
            starter_code: "function modPow(base, exp, modulus) {\n  if (modulus === 1) return 0;\n  let result = 1;\n  let b = ((base % modulus) + modulus) % modulus;\n  let e = exp;\n  // Repeated squaring loop\n  \n  return result;\n}\n\n// Diffie-Hellman sanity check (g=5, p=23, Alice a=6, Bob b=15)\nconst A = modPow(5, 6, 23);\nconst B = modPow(5, 15, 23);\nconsole.log(\"Shared secret:\", modPow(B, 6, 23), \"==\", modPow(A, 15, 23));\n".to_string(),
            solution_code: "function modPow(base, exp, modulus) {\n  if (modulus === 1) return 0;\n  let result = 1;\n  let b = ((base % modulus) + modulus) % modulus;\n  let e = exp;\n  while (e > 0) {\n    if (e % 2 === 1) result = (result * b) % modulus;\n    e = Math.floor(e / 2);\n    b = (b * b) % modulus;\n  }\n  return result;\n}\n\nconst A = modPow(5, 6, 23);\nconst B = modPow(5, 15, 23);\nconsole.log(\"Shared secret:\", modPow(B, 6, 23), \"==\", modPow(A, 15, 23));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "While `e > 0`: if `e % 2 === 1`, multiply `result = (result * b) % modulus`.".to_string(),
                "Then halve `e = Math.floor(e / 2)` and square `b = (b * b) % modulus`.".to_string(),
            ],
            steps: vec![
                step("small", "Compute 2^10 mod 1000 === 24", "modPow(2, 10, 1000) === 24 && modPow(5, 0, 23) === 1"),
                step("dh", "Diffie-Hellman both sides derive secret 2", "modPow(modPow(5, 15, 23), 6, 23) === 2 && modPow(modPow(5, 6, 23), 15, 23) === 2"),
            ],
            concepts: vec!["cs_cryptography".to_string()],
        }),
        ("ka-computer-science", "u5-crypto", "t3-entropy") => Some(CodingChallenge {
            id: "ka-cs-u5-t3-entropy".to_string(),
            title: "Challenge: Shannon Entropy & Even Parity".to_string(),
            language: "javascript".to_string(),
            instructions_md: "Compute **Shannon entropy** in bits per symbol:\n\n`H = -sum( p_i * Math.log2(p_i) )`\n\nAlso write `hasEvenParity(bits)` returning `true` when a binary string has an even number of `'1'` bits.".to_string(),
            starter_code: "function shannonEntropy(text) {\n  if (!text) return 0;\n  const counts = {};\n  for (const ch of text) counts[ch] = (counts[ch] || 0) + 1;\n  let h = 0;\n  // Sum -p * Math.log2(p) over character counts\n  \n  return h;\n}\n\nfunction hasEvenParity(bits) {\n  // Return true if there is an even count of '1' characters\n  \n  return false;\n}\n\nconsole.log(\"Entropy of AABB:\", shannonEntropy(\"AABB\"));\n".to_string(),
            solution_code: "function shannonEntropy(text) {\n  if (!text) return 0;\n  const counts = {};\n  for (const ch of text) counts[ch] = (counts[ch] || 0) + 1;\n  let h = 0;\n  for (const k of Object.keys(counts)) {\n    const p = counts[k] / text.length;\n    h -= p * Math.log2(p);\n  }\n  return h;\n}\n\nfunction hasEvenParity(bits) {\n  let ones = 0;\n  for (const ch of bits) if (ch === '1') ones++;\n  return ones % 2 === 0;\n}\n\nconsole.log(\"Entropy of AABB:\", shannonEntropy(\"AABB\"));\n".to_string(),
            seed_sql: None,
            hints: vec![
                "For each key `k`, compute `p = counts[k] / text.length` and subtract `p * Math.log2(p)` from `h`.".to_string(),
                "For parity, count `'1'` characters and check `ones % 2 === 0`.".to_string(),
            ],
            steps: vec![
                step("zero-ent", "Uniform string 'AAAA' has 0 bits entropy", "Math.abs(shannonEntropy('AAAA')) < 1e-6"),
                step("one-ent", "Balanced string 'AABB' has 1.0 bit; 'ABCD' has 2.0 bits", "Math.abs(shannonEntropy('AABB') - 1) < 1e-6 && Math.abs(shannonEntropy('ABCD') - 2) < 1e-6"),
                step("parity", "hasEvenParity checks '1' bit count", "hasEvenParity('1010') === true && hasEvenParity('1011') === false"),
            ],
            concepts: vec!["cs_cryptography".to_string()],
        }),

        // ===================================================================
        // ka-html-css-web — Intro to HTML/CSS: Making Webpages
        // ===================================================================
        ("ka-html-css-web", "u1-html-structure", "t1-headings-lists") => Some(CodingChallenge {
            id: "ka-web-u1-t1-structure".to_string(),
            title: "Challenge: Semantic Library Page".to_string(),
            language: "html_css".to_string(),
            instructions_md: "Build a clean semantic HTML card introducing your favorite learning subject:\n- Include one `<h1>` heading.\n- Include a short `<p>` paragraph.\n- Add a `<ul>` list with at least **3** `<li>` topics.".to_string(),
            starter_code: "<article>\n  <h1>My Study Atlas</h1>\n  <p>Write a short sentence about what you want to learn.</p>\n  <!-- Add a <ul> with at least 3 <li> items -->\n</article>\n".to_string(),
            solution_code: "<article>\n  <h1>My Study Atlas</h1>\n  <p>Exploring interconnected ideas offline at my own pace.</p>\n  <ul>\n    <li>Algorithms &amp; Logic</li>\n    <li>Astronomy &amp; Orbits</li>\n    <li>Solarpunk Architecture</li>\n  </ul>\n</article>\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Wrap your list items in `<ul> ... </ul>`, each inside `<li>...</li>`.".to_string(),
            ],
            steps: vec![
                step("h1", "Include an <h1> heading", "!!document.querySelector('#preview-root h1')"),
                step("p", "Include a <p> paragraph with text", "((document.querySelector('#preview-root p') || {}).textContent || '').trim().length >= 5"),
                step("ul", "Include a <ul> with at least 3 <li> items", "document.querySelectorAll('#preview-root ul li').length >= 3"),
            ],
            concepts: vec!["web_html_structure".to_string()],
        }),
        ("ka-html-css-web", "u2-css-selectors", "t1-colors-classes") => Some(CodingChallenge {
            id: "ka-web-u2-t1-colors".to_string(),
            title: "Challenge: CSS Classes & Solarpunk Palette".to_string(),
            language: "html_css".to_string(),
            instructions_md: "Style a webpage using CSS classes inside a `<style>` tag:\n- Give `.hero` a non-white `background-color` (e.g. `#121024`).\n- Give `.accent` a custom `color` (e.g. `#17e8e2`).\n- Add at least two elements using your classes.".to_string(),
            starter_code: "<style>\n  .hero {\n    padding: 18px;\n    border-radius: 10px;\n    /* Add a background-color and text color */\n  }\n  .accent {\n    /* Add a bright accent color */\n  }\n</style>\n<section class=\"hero\">\n  <h2 class=\"accent\">Library of Loci</h2>\n  <p>Calm spaces for lifelong study.</p>\n</section>\n".to_string(),
            solution_code: "<style>\n  .hero {\n    padding: 18px;\n    border-radius: 10px;\n    background-color: #121024;\n    color: #f0f4ff;\n  }\n  .accent {\n    color: #17e8e2;\n  }\n</style>\n<section class=\"hero\">\n  <h2 class=\"accent\">Library of Loci</h2>\n  <p>Calm spaces for lifelong study.</p>\n</section>\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Add `background-color: #121024; color: #f0f4ff;` to `.hero` and `color: #17e8e2;` to `.accent`.".to_string(),
            ],
            steps: vec![
                step("style-tag", "Use a <style> tag for CSS rules", "!!document.querySelector('#preview-root style')"),
                step("hero-bg", "Give .hero a custom background color", "getComputedStyle(document.querySelector('#preview-root .hero')).backgroundColor !== 'rgba(0, 0, 0, 0)'"),
                step("accent-color", "Style .accent with a distinct text color", "getComputedStyle(document.querySelector('#preview-root .accent')).color !== getComputedStyle(document.querySelector('#preview-root .hero')).color"),
            ],
            concepts: vec!["web_css_styling".to_string()],
        }),
        ("ka-html-css-web", "u3-box-layout", "t1-box-model") => Some(CodingChallenge {
            id: "ka-web-u3-t1-box".to_string(),
            title: "Challenge: Box Model Card Layout".to_string(),
            language: "html_css".to_string(),
            instructions_md: "Master the CSS Box Model (`content`, `padding`, `border`, `margin`):\n- Give `.card` at least `16px` of `padding`.\n- Add a visible `border` (`>= 1px`).\n- Set a `margin` greater than `0px`.".to_string(),
            starter_code: "<style>\n  .card {\n    background: #181430;\n    color: #eef2ff;\n    /* Add padding, border, and margin */\n  }\n</style>\n<div class=\"card\">\n  <h3>Concept Card</h3>\n  <p>Padding breathes inside the border; margin spaces outside.</p>\n</div>\n".to_string(),
            solution_code: "<style>\n  .card {\n    background: #181430;\n    color: #eef2ff;\n    padding: 20px;\n    border: 2px solid #17e8e2;\n    margin: 16px;\n    border-radius: 12px;\n  }\n</style>\n<div class=\"card\">\n  <h3>Concept Card</h3>\n  <p>Padding breathes inside the border; margin spaces outside.</p>\n</div>\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Add `padding: 20px; border: 2px solid #17e8e2; margin: 16px;` inside `.card`.".to_string(),
            ],
            steps: vec![
                step("pad", "Apply >= 16px padding on .card", "parseFloat(getComputedStyle(document.querySelector('#preview-root .card')).paddingTop) >= 16"),
                step("border", "Apply a visible border on .card", "parseFloat(getComputedStyle(document.querySelector('#preview-root .card')).borderTopWidth) >= 1"),
                step("margin", "Apply outer margin > 0px on .card", "parseFloat(getComputedStyle(document.querySelector('#preview-root .card')).marginTop) > 0"),
            ],
            concepts: vec!["web_layout".to_string()],
        }),
        ("ka-html-css-web", "u4-flexbox-a11y", "t1-flex-nav") => Some(CodingChallenge {
            id: "ka-web-u4-t1-flex".to_string(),
            title: "Challenge: Accessible Flexbox Navigation".to_string(),
            language: "html_css".to_string(),
            instructions_md: "Create a horizontal navigation bar using **Flexbox** and semantic `<nav>` markup:\n- Use `<nav aria-label=\"Main navigation\">`.\n- Set `display: flex` and `gap` on `nav`.\n- Include at least **3** `<a>` links inside `<nav>`.".to_string(),
            starter_code: "<style>\n  nav {\n    background: #141226;\n    padding: 12px 16px;\n    /* Turn this into a flex row with gap */\n  }\n  nav a {\n    color: #17e8e2;\n    text-decoration: none;\n  }\n</style>\n<nav aria-label=\"Main navigation\">\n  <a href=\"#courses\">Courses</a>\n  <a href=\"#atlas\">Atlas</a>\n  <!-- Add a third link -->\n</nav>\n".to_string(),
            solution_code: "<style>\n  nav {\n    background: #141226;\n    padding: 12px 16px;\n    display: flex;\n    gap: 16px;\n    align-items: center;\n    border-radius: 10px;\n  }\n  nav a {\n    color: #17e8e2;\n    text-decoration: none;\n    font-weight: 600;\n  }\n</style>\n<nav aria-label=\"Main navigation\">\n  <a href=\"#courses\">Courses</a>\n  <a href=\"#atlas\">Atlas</a>\n  <a href=\"#practice\">Practice</a>\n</nav>\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Add `display: flex; gap: 16px;` to the `nav` CSS rule and add a third `<a>` tag.".to_string(),
            ],
            steps: vec![
                step("aria", "Add aria-label on <nav>", "!!document.querySelector('#preview-root nav[aria-label]')"),
                step("flex", "Use display: flex on <nav>", "getComputedStyle(document.querySelector('#preview-root nav')).display === 'flex'"),
                step("links", "Include at least 3 navigation links", "document.querySelectorAll('#preview-root nav a').length >= 3"),
            ],
            concepts: vec!["web_accessibility".to_string()],
        }),

        // ===================================================================
        // ka-sql-databases — Intro to SQL: Querying & Managing Data
        // ===================================================================
        ("ka-sql-databases", "u1-sql-basics", "t1-create-select") => Some(CodingChallenge {
            id: "ka-sql-u1-t1-store".to_string(),
            title: "Challenge: Bookshop Inventory Table".to_string(),
            language: "sql".to_string(),
            instructions_md: "Create a table called `books` with columns `(id, title, pages)` and insert at least **3** books, then run `SELECT * FROM books;` to display your table.".to_string(),
            starter_code: "-- Create the books table, insert 3+ rows, and SELECT them\nCREATE TABLE books (id INTEGER, title TEXT, pages INTEGER);\nINSERT INTO books VALUES (1, 'Elements', 320);\n\nSELECT * FROM books;\n".to_string(),
            solution_code: "CREATE TABLE books (id INTEGER, title TEXT, pages INTEGER);\nINSERT INTO books VALUES (1, 'Elements', 320);\nINSERT INTO books VALUES (2, 'Star Atlas', 210);\nINSERT INTO books VALUES (3, 'Craft of Code', 280);\n\nSELECT * FROM books;\n".to_string(),
            seed_sql: None,
            hints: vec![
                "Add two more `INSERT INTO books VALUES (...);` statements before your final `SELECT * FROM books;`.".to_string(),
            ],
            steps: vec![
                step("table", "Create the books table", "!!__sqlTables.books"),
                step("rows", "Insert at least 3 rows into books", "__sqlTables.books && __sqlTables.books.rows.length >= 3"),
                step("select", "Return all rows with SELECT * FROM books", "__sqlResult && __sqlResult.rows.length >= 3"),
            ],
            concepts: vec!["sql_basics".to_string()],
        }),
        ("ka-sql-databases", "u2-sql-filter", "t1-where-order") => Some(CodingChallenge {
            id: "ka-sql-u2-t1-songs".to_string(),
            title: "Challenge: Filter & Sort Songs".to_string(),
            language: "sql".to_string(),
            instructions_md: "The `songs` table is pre-loaded with `(id, title, artist, mood, duration_sec)`. Query all `'calm'` songs longer than `180` seconds, ordered by `duration_sec DESC`.".to_string(),
            starter_code: "-- Query title, artist, duration_sec for calm songs > 180s, longest first\nSELECT title, artist, duration_sec\nFROM songs;\n".to_string(),
            solution_code: "SELECT title, artist, duration_sec\nFROM songs\nWHERE mood = 'calm' AND duration_sec > 180\nORDER BY duration_sec DESC;\n".to_string(),
            seed_sql: Some("CREATE TABLE songs (id INTEGER, title TEXT, artist TEXT, mood TEXT, duration_sec INTEGER);\nINSERT INTO songs VALUES (1, 'Nebula Drift', 'Sol', 'calm', 245);\nINSERT INTO songs VALUES (2, 'Quiet Tea', 'Mina', 'calm', 150);\nINSERT INTO songs VALUES (3, 'Lantern Walk', 'Oren', 'calm', 310);\nINSERT INTO songs VALUES (4, 'Pulse Run', 'Vex', 'upbeat', 260);\nINSERT INTO songs VALUES (5, 'Morning Dew', 'Kira', 'calm', 195);".to_string()),
            hints: vec![
                "Add `WHERE mood = 'calm' AND duration_sec > 180`.".to_string(),
                "End with `ORDER BY duration_sec DESC;` so `'Lantern Walk'` (310s) appears first.".to_string(),
            ],
            steps: vec![
                step("count", "Return exactly the 3 matching calm songs (> 180s)", "__sqlResult && __sqlResult.rows.length === 3"),
                step("order", "Order results longest first (Lantern Walk first)", "__sqlResult && __sqlResult.rows[0] && __sqlResult.rows[0][0] === 'Lantern Walk' && __sqlResult.rows[2][0] === 'Morning Dew'"),
            ],
            concepts: vec!["sql_filtering".to_string()],
        }),
        ("ka-sql-databases", "u3-sql-aggregate", "t1-group-having") => Some(CodingChallenge {
            id: "ka-sql-u3-t1-group".to_string(),
            title: "Challenge: Study Minutes by Subject".to_string(),
            language: "sql".to_string(),
            instructions_md: "The `sessions` table tracks `(id, subject, minutes)`. Summarize **total minutes per subject** using `GROUP BY subject` and `SUM(minutes) AS total_min`, keeping only subjects with `HAVING SUM(minutes) >= 60`.".to_string(),
            starter_code: "SELECT subject, SUM(minutes) AS total_min\nFROM sessions\n-- Add GROUP BY and HAVING\n;\n".to_string(),
            solution_code: "SELECT subject, SUM(minutes) AS total_min\nFROM sessions\nGROUP BY subject\nHAVING SUM(minutes) >= 60\nORDER BY total_min DESC;\n".to_string(),
            seed_sql: Some("CREATE TABLE sessions (id INTEGER, subject TEXT, minutes INTEGER);\nINSERT INTO sessions VALUES (1, 'Math', 40);\nINSERT INTO sessions VALUES (2, 'Math', 35);\nINSERT INTO sessions VALUES (3, 'German', 50);\nINSERT INTO sessions VALUES (4, 'German', 45);\nINSERT INTO sessions VALUES (5, 'Music', 25);\nINSERT INTO sessions VALUES (6, 'Physics', 60);".to_string()),
            hints: vec![
                "Group rows with `GROUP BY subject`.".to_string(),
                "Filter groups with `HAVING SUM(minutes) >= 60`.".to_string(),
            ],
            steps: vec![
                step("groups", "Return the 3 subjects with >= 60 total minutes", "__sqlResult && __sqlResult.rows.length === 3"),
                step("totals", "Verify German totals 95 and Math totals 75", "__sqlResult && __sqlResult.rows.some(r => r[0] === 'German' && Number(r[1]) === 95) && __sqlResult.rows.some(r => r[0] === 'Math' && Number(r[1]) === 75)"),
            ],
            concepts: vec!["sql_aggregation".to_string()],
        }),
        ("ka-sql-databases", "u4-sql-joins", "t1-inner-join") => Some(CodingChallenge {
            id: "ka-sql-u4-t1-joins".to_string(),
            title: "Challenge: Relational JOIN Query".to_string(),
            language: "sql".to_string(),
            instructions_md: "Combine two relational tables using `INNER JOIN`:\n- `learners (id, name)`\n- `courses (id, learner_id, title)`\n\nReturn `learners.name` and `courses.title` for every enrolled course, ordered by `learners.name ASC`.".to_string(),
            starter_code: "SELECT learners.name, courses.title\nFROM learners\n-- Add INNER JOIN courses ON ...\n;\n".to_string(),
            solution_code: "SELECT learners.name, courses.title\nFROM learners\nINNER JOIN courses ON learners.id = courses.learner_id\nORDER BY learners.name ASC;\n".to_string(),
            seed_sql: Some("CREATE TABLE learners (id INTEGER, name TEXT);\nCREATE TABLE courses (id INTEGER, learner_id INTEGER, title TEXT);\nINSERT INTO learners VALUES (1, 'Ada');\nINSERT INTO learners VALUES (2, 'Linus');\nINSERT INTO learners VALUES (3, 'Grace');\nINSERT INTO courses VALUES (10, 1, 'Calculus');\nINSERT INTO courses VALUES (11, 1, 'Music Theory');\nINSERT INTO courses VALUES (12, 3, 'Compilers');".to_string()),
            hints: vec![
                "Join on the foreign key: `INNER JOIN courses ON learners.id = courses.learner_id`.".to_string(),
            ],
            steps: vec![
                step("join-rows", "Return 3 joined enrollment rows (Ada x2, Grace x1)", "__sqlResult && __sqlResult.rows.length === 3"),
                step("ordered", "Verify Ada appears first and Grace appears last", "__sqlResult && __sqlResult.rows[0][0] === 'Ada' && __sqlResult.rows[2][0] === 'Grace'"),
            ],
            concepts: vec!["sql_joins".to_string()],
        }),

        _ => None,
    }
}

/// Write missing built-in `challenge.json` files into an installed course and register their
/// `"challenge"` `LessonAsset` entries in `manifest`. Returns `true` if `manifest` changed.
pub fn backfill_course_builtin_challenges(
    course_dir: &Path,
    manifest: &mut CourseManifest,
) -> bool {
    let mut changed = false;
    for mo in &mut manifest.modules {
        for les in &mut mo.lessons {
            if let Some(ch) = builtin_challenge_for_topic(&manifest.id, &mo.id, &les.id) {
                let lesson_dir = course_dir.join(&mo.id).join(&les.id);
                let ch_path = lesson_dir.join("challenge.json");
                if !ch_path.is_file() {
                    let _ = fs::create_dir_all(&lesson_dir);
                    if let Ok(json) = serde_json::to_string_pretty(&ch) {
                        let _ = fs::write(&ch_path, json);
                    }
                }
                if !les.assets.iter().any(|a| a.asset_type == "challenge") {
                    les.assets.push(LessonAsset {
                        asset_type: "challenge".to_string(),
                        file: "challenge.json".to_string(),
                        html_file: None,
                        source_platform: Some("anamnesis-builtin-challenge".to_string()),
                        external_url: if les.source_url.is_empty() {
                            None
                        } else {
                            Some(les.source_url.clone())
                        },
                        status: "archived".to_string(),
                    });
                    changed = true;
                }
            }
        }
    }
    changed
}

/// Load `<lesson_dir>/challenge.json` (or materialize the built-in challenge on demand if absent).
pub fn load_or_backfill_lesson_challenge(
    course_dir: &Path,
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
) -> Result<Option<CodingChallenge>, String> {
    let lesson_dir = course_dir.join(module_id).join(lesson_id);
    let ch_path = lesson_dir.join("challenge.json");
    if ch_path.is_file() {
        let raw = fs::read_to_string(&ch_path)
            .map_err(|e| format!("Failed reading challenge.json: {e}"))?;
        let parsed: CodingChallenge = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid challenge.json: {e}"))?;
        return Ok(Some(parsed));
    }
    if let Some(ch) = builtin_challenge_for_topic(course_id, module_id, lesson_id) {
        let _ = fs::create_dir_all(&lesson_dir);
        if let Ok(json) = serde_json::to_string_pretty(&ch) {
            let _ = fs::write(&ch_path, json);
        }
        return Ok(Some(ch));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_fifteen_ka_cs_topics_have_valid_builtin_challenges() {
        let topics = [
            ("u1-binary-info", "t1-bits"),
            ("u1-binary-info", "t2-text-images"),
            ("u1-binary-info", "t3-compression"),
            ("u2-programming", "t1-variables"),
            ("u2-programming", "t2-logic-loops"),
            ("u2-programming", "t3-functions"),
            ("u3-algorithms", "t1-search"),
            ("u3-algorithms", "t2-sorting"),
            ("u3-algorithms", "t3-graphs"),
            ("u4-internet", "t1-ip-dns"),
            ("u4-internet", "t2-tcp-http"),
            ("u4-internet", "t3-web-security"),
            ("u5-crypto", "t1-ciphers"),
            ("u5-crypto", "t2-public-key"),
            ("u5-crypto", "t3-entropy"),
        ];
        for (m, l) in topics {
            let ch = builtin_challenge_for_topic("ka-computer-science", m, l)
                .unwrap_or_else(|| panic!("Missing challenge for {m}/{l}"));
            assert!(!ch.steps.is_empty());
            assert!(!ch.solution_code.is_empty());
            assert!(!ch.hints.is_empty());
            assert!(matches!(ch.language.as_str(), "javascript" | "pjs_canvas"));
        }
    }

    #[test]
    fn html_css_and_sql_courses_have_valid_builtin_challenges() {
        for (c, m, l, lang) in [
            ("ka-html-css-web", "u1-html-structure", "t1-headings-lists", "html_css"),
            ("ka-html-css-web", "u2-css-selectors", "t1-colors-classes", "html_css"),
            ("ka-html-css-web", "u3-box-layout", "t1-box-model", "html_css"),
            ("ka-html-css-web", "u4-flexbox-a11y", "t1-flex-nav", "html_css"),
            ("ka-sql-databases", "u1-sql-basics", "t1-create-select", "sql"),
            ("ka-sql-databases", "u2-sql-filter", "t1-where-order", "sql"),
            ("ka-sql-databases", "u3-sql-aggregate", "t1-group-having", "sql"),
            ("ka-sql-databases", "u4-sql-joins", "t1-inner-join", "sql"),
        ] {
            let ch = builtin_challenge_for_topic(c, m, l).unwrap();
            assert_eq!(ch.language, lang);
            assert!(!ch.steps.is_empty());
        }
    }
}
