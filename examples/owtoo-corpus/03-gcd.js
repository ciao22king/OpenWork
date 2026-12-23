let a = 48;
let b = 36;
let steps = 0;
for (let guard = 1; guard <= 20; guard++) {
  if (a > b) {
    a = a - b;
    steps += 1;
  } else if (b > a) {
    b = b - a;
    steps += 1;
  }
}
console.log(a);
console.log(steps);
