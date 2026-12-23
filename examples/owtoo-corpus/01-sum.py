def add(a, b):
    return a + b

total = 0
for i in range(1, 6):
    total += i
step = 10
for k in range(1, 4):
    total += step
    step += 10
i = 0
for j in range(1, 4):
    i += 1
if total > 10:
    print(f"big")
    print(f"{total}")
else:
    print("small")
print(add(total, i))
