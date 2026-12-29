// Mailboxes, semaphores and processes as objects (15.3, 15.4 and 9.7).
// Same in: none. In Verilator 5.020 two processes have the only key at time 42, and it has no `x`.
`timescale 1ns/1ns
package pk;
  typedef struct { int id; string name; logic [3:0] kind; } item_t;
endpackage
module top;
  import pk::*;
  mailbox #(int) numbers = new(2);
  mailbox #(item_t) items = new();
  semaphore bus = new(1);
  semaphore none;
  mailbox #(string) texts;
  int sum;
  task automatic user(int id, int hold);
    bus.get();
    $display("%0t bus to %0d", $time, id);
    #hold;
    bus.put(1);
  endtask
  initial begin : producer
    for (int i = 0; i < 6; i++) begin
      numbers.put(i * i);
      $display("%0t put %0d, %0d inside", $time, i * i, numbers.num());
    end
  end
  initial begin : consumer
    int n;
    repeat (6) begin
      #5 numbers.get(n);
      sum += n;
      $display("%0t got %0d", $time, n);
    end
    if (!numbers.try_get(n)) $display("%0t empty", $time);
    if (numbers.try_put(7)) $display("try_put");
    if (numbers.try_peek(n)) $display("peek %0d of %0d", n, numbers.num());
    numbers.peek(n);
    $display("still %0d", numbers.num());
  end
  initial begin : records
    item_t it, back;
    fork
      begin items.get(back); $display("%0t item %0d %s %h", $time, back.id, back.name, back.kind); end
    join_none
    #7;
    it.id = 42; it.name = {"re", "cord"}; it.kind = 4'b1x01;
    items.put(it);
    it.name = "changed";
    wait fork;
  end
  initial begin : keys
    #40;
    for (int i = 0; i < 3; i++) begin
      automatic int k = i;
      fork user(k, 2 + k); join_none
    end
    wait fork;
    $display("%0t keys %0d", $time, bus.try_get(1));
    $display("no key %0d", bus.try_get());
    bus.put(3);
    $display("keys %0d %0d", bus.try_get(4), bus.try_get(3));
    if (texts == null) $display("null");
    texts = new;
    if (texts != null) $display("made");
    fork begin string s; texts.get(s); $display("%0t text %s", $time, s); end join_none
    #1 texts.put("hello");
    #1;
    if (none == null) $display("none");
  end
  initial begin : jobs
    process job, own;
    #60;
    own = process::self();
    fork
      begin job = process::self(); #10 $display("%0t job done", $time); end
    join_none
    #1 $display("job %0d own %0d", job.status() == process::WAITING, own.status() == process::RUNNING);
    job.await();
    $display("%0t after %0d", $time, job.status() == process::FINISHED);
    fork
      begin job = process::self(); #10 $display("never"); end
    join_none
    #2 job.kill();
    $display("%0t killed %0d", $time, job.status() == process::KILLED);
    #30 $display("%0t sum %0d", $time, sum);
    $finish;
  end
endmodule
