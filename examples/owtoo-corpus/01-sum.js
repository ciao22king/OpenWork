function add(a, b) {
  return a + b;
}
let total = 0;
for (let i = 1; i < 6; i++) {
  total += i;
}
let step = 10;
for (let k = 1; k < 4; k++) {
  total += step;
  step += 10;
}
let i = 0;
for (let j = 1; j < 4; j++) {
  i++;
}
if (total > 10) {
  console.log("big");
  console.log(total);
} else {
  console.log("small");
}
console.log(add(total, i));
