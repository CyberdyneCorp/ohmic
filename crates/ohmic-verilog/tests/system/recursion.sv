// Functions without a result that call themselves (13.4.1 and 13.4.2).
// Same in: icarus. Verilator 5.020 mixes up the variables of two functions that call each other.
module top;
    int moves, total;
    function automatic void hanoi(int n, int from, int to, int by);
        if (n == 0) return;
        hanoi(n - 1, from, by, to);
        moves++;
        total = total * 3 + from * 2 + to;
        if (n == 4) $display("disc %0d from %0d to %0d after %0d", n, from, to, moves);
        hanoi(n - 1, by, to, from);
    endfunction
    function automatic void ping(int n);
        int own;
        own = n * 10;
        if (n > 0) pong(n - 1);
        $display("ping %0d %0d", n, own);
    endfunction
    function automatic void pong(int n);
        int own;
        own = n * 100;
        if (n > 0) ping(n - 1);
        $display("pong %0d %0d", n, own);
    endfunction
    int data[8];
    function automatic void sort(int low, int high);
        int i, j, middle, kept;
        i = low; j = high; middle = data[(low + high) / 2];
        while (i <= j) begin
            while (data[i] < middle) i++;
            while (data[j] > middle) j--;
            if (i <= j) begin
                kept = data[i]; data[i] = data[j]; data[j] = kept;
                i++; j--;
            end
        end
        if (low < j) sort(low, j);
        if (i < high) sort(i, high);
    endfunction
    initial begin
        hanoi(5, 1, 3, 2);
        $display("%0d moves, %0d", moves, total);
        ping(4);
        #1 pong(3);
        for (int i = 0; i < 8; i++) data[i] = (i * 37 + 11) % 23;
        sort(0, 7);
        for (int i = 0; i < 8; i++) $display("%0d", data[i]);
    end
endmodule
