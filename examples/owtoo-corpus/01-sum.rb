def add(a, b)
  return a + b
end

total = 0
for i in 1..5
  total += i
end
step = 10
for k in 1..3
  total += step
  step += 10
end
i = 0
for j in 1..3
  i += 1
end
if total > 10
  puts "big"
  puts "#{total}"
else
  puts "small"
end
puts add(total, i)
