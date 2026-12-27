// Memories, part selects of all forms, and places that do not exist.
`timescale 1ns/1ns
module top;
    reg [7:0] m [0:15]; reg [11:0] up [7:4]; reg [3:0] two [0:2][1:0]; reg [0:7] rising; reg [31:0] word; reg [7:-4] low; integer list [1:3];
    integer i, j; reg [3:0] a; reg [1:0] x;
    wire [7:0] now = m[a]; wire [3:0] nib = word[a*4 +: 4]; wire one = word[i];
    initial begin
        for (i = 0; i < 16; i = i + 1) m[i] = i * 17 + 3;
        for (i = 3; i < 9; i = i + 1) up[i] = i * 100;
        for (i = 0; i < 3; i = i + 1) for (j = 0; j < 2; j = j + 1) two[i][j] = i * 4 + j;
        for (i = 0; i < 5; i = i + 1) begin list[i] = -i; $display("%0d %h %h %0d", i, up[i+3], two[i][1], list[i]); end
        word = 32'h89abcdef; rising = 8'b1101_0010; low = 12'ha5c;
        for (i = 0; i < 9; i = i + 1) begin a = i; #1 $display("%h %h %b", now, nib, one); end
        $display("%b %b %b %b", rising[0:3], rising[2 +: 3], rising[5 -: 2], rising[7]);
        $display("%h %h %h %b", low[7:0], low[-1:-4], low[3 -: 4], low[-2]);
        $display("%b %b %b", word[35:28], word[i*100], word[30 +: 4]);
        word[7:0] = 8'h11; word[12 +: 8] = 8'h22; word[31 -: 4] = 4'h3; word[33:30] = 4'b0101; $display("%h", word);
        rising[2:5] = 4'hf; rising[7] = 1'bx; $display("%b", rising); low[-4] = 1; low[7 -: 2] = 0; $display("%h", low);
        x = 2'b1x; m[x] = 0; word[x] = 1; $display("%h %b %b %b", m[2], m[x], word[x], word[x +: 2]);
        m[3][7:4] = 4'hc; m[3][0] = 0; $display("%h %h %b", m[3], m[3][6:2], m[4][a]);
        {word[3:0], m[1], a} = 16'hbeef; $display("%h %h %h", word, m[1], a);
        {a, word[31:16]} <= 20'h54321; #1 $display("%h %h", a, word);
        for (i = 0; i < 4; i = i + 1) m[i] <= m[i+1]; #1 $display("%h %h %h %h", m[0], m[1], m[2], m[3]);
    end
endmodule
