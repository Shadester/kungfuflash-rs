; The C64 side of `kff serve`: LOAD and SAVE of one device number go to a folder
; on the computer. Stays at $cd00; SYS 52480 turns it on again after
; RUN/STOP+RESTORE.
;
; C64 to host: "KF", then
;   "L", address lo, hi, secondary address, 0, name length, name
;   "S", start lo, hi, end lo, hi, name length, name
; Host to C64: error code (0: none), message length, message.
; After a load is accepted: the C64 sends a byte, the host address, length, data.
; After a save is accepted: the C64 sends the data, the host replies once more.
;
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ serve.s -o serve.prg && rm serve.o
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ --asm-define ACIA serve.s -o serve-vice.prg && rm serve.o

.include "usb.inc"

RESIDENT = $cd00
STATUS  = $90
VERIFY  = $93
MSGFLG  = $9d           ; bit 7: messages on, as in direct mode
SAL     = $ac
EAL     = $ae
NAMELEN = $b7
SECOND  = $b9
DEVICE  = $ba
NAME    = $bb
START   = $c1
MEMUSS  = $c3
ILOAD   = $0330
ISAVE   = $0332
CHROUT  = $ffd2
NEW     = $a644
READY   = $a474
MESSAGE_MAX = 40        ; the host keeps to this

; The 6551 in VICE loses bytes during an interrupt.
.macro interrupts_off
.ifdef ACIA
        sei
.endif
.endmacro
.macro interrupts_on
.ifdef ACIA
        cli
.endif
.endmacro

        ldx #0
copy:   lda image,x
        sta RESIDENT,x
        lda image+$100,x
        sta RESIDENT+$100,x
        lda image+$200,x
        sta RESIDENT+$200,x
        inx
        bne copy
        usb_init
        jsr RESIDENT
        jsr NEW
        jmp READY

image:
.org RESIDENT
        jmp install
device: .byte 8                 ; the host changes this before it sends the file

install:
        lda ILOAD+1
        cmp #>load
        beq :+                  ; already on
        sta oldload+1
        lda ILOAD
        sta oldload
        lda ISAVE
        sta oldsave
        lda ISAVE+1
        sta oldsave+1
        lda #<load
        sta ILOAD
        lda #>load
        sta ILOAD+1
        lda #<save
        sta ISAVE
        lda #>save
        sta ISAVE+1
:       rts

load:   sta VERIFY
        lda DEVICE
        cmp device
        beq :+
        lda VERIFY
        jmp (oldload)
:       tsx
        stx stack
        interrupts_off
        lda #0
        sta STATUS
        sta args+3
        lda MEMUSS
        sta args
        lda MEMUSS+1
        sta args+1
        lda SECOND
        sta args+2
        lda #'L'
        jsr request
        bcc :+
        jmp end
:       jsr put                 ; the screen has scrolled: ready for the data
        jsr get
        sta EAL
        jsr get
        sta EAL+1
        jsr get
        sta count
        jsr get
        sta count+1
        ldy #0
        lda VERIFY
        bne next

        ldy EAL                 ; the low byte is in Y meanwhile
        lda #0
        sta EAL
        ldx count
        beq :+
        inc count+1             ; also a part of a page
:       lda count+1
        beq stored
fast:   if_empty late           ; this loop sets the speed
        lda USB_DATA
here:   sta (EAL),y
        iny
        bne :+
        inc EAL+1
:       dex
        bne fast
        dec count+1
        bne fast
stored: sty EAL
        jmp loaded
late:   jsr get                 ; gives up after some time
        jmp here

next:   lda count
        ora count+1
        beq loaded
        jsr get
        cmp (EAL),y
        beq same
        lda #$10
        ora STATUS
        sta STATUS
same:   inc EAL
        bne :+
        inc EAL+1
:       lda count
        bne :+
        dec count+1
:       dec count
        jmp next
loaded: lda #$40                ; end of file
        ora STATUS
        sta STATUS
        ldx EAL
        ldy EAL+1
        clc
end:    interrupts_on
        rts

save:   lda DEVICE
        cmp device
        beq :+
        jmp (oldsave)
:       tsx
        stx stack
        interrupts_off
        lda #0
        sta STATUS
        lda START
        sta args
        sta SAL
        lda START+1
        sta args+1
        sta SAL+1
        lda EAL
        sta args+2
        lda EAL+1
        sta args+3
        lda #'S'
        jsr request
        bcs end
        ldy #0
more:   lda (SAL),y
        jsr put
        inc SAL
        bne :+
        inc SAL+1
:       lda SAL
        cmp EAL
        bne more
        lda SAL+1
        cmp EAL+1
        bne more
        jsr reply
        jmp end

; Send request A and show the reply. Carry set: refused, with the error in A.
request:
        pha
drain:  if_received old         ; left over from an earlier failure
        lda #'K' & $7f
        jsr put
        lda #'F' & $7f
        jsr put
        pla
        and #$7f
        jsr put
        ldx #0
:       lda args,x
        jsr put
        inx
        cpx #4
        bne :-
        lda NAMELEN
        jsr put
        ldy #0
:       cpy NAMELEN
        beq reply
        lda (NAME),y
        jsr put
        iny
        bne :-
reply:  jsr get
        sta code
        jsr get
        sta length
        ldx #0
:       cpx length
        beq :+
        jsr get
        sta message,x
        inx
        bne :-
:       bit MSGFLG
        bpl quiet
        ldx #0
:       cpx length
        beq quiet
        lda message,x
        jsr CHROUT
        inx
        bne :-
quiet:  lda code
        cmp #1
        rts
old:    lda USB_DATA
        jmp drain

; Get and put change only A. Without an answer for about 4 s they leave the
; whole LOAD or SAVE with DEVICE NOT PRESENT.
get:    if_received got
        jsr patience
:       if_received got
        jsr tick
        jmp :-
got:    lda USB_DATA
        rts

put:    sta byte
        if_sendable send
        jsr patience
:       if_sendable send
        jsr tick
        jmp :-
send:   lda byte
        sta USB_DATA
        rts

patience:
        lda #0
        sta timer
        sta timer+1
        lda #<-2
        sta timer+2
        rts
tick:   inc timer
        bne :+
        inc timer+1
        bne :+
        inc timer+2
        beq fail
:       rts
fail:   ldx stack
        txs
        interrupts_on
        lda #5
        sec
        rts

oldload: .word 0
oldsave: .word 0
args:   .res 4
count:  .word 0
timer:  .res 3
stack:  .byte 0
code:   .byte 0
length: .byte 0
byte:   .byte 0
message: .res MESSAGE_MAX
.assert * <= RESIDENT+$300, error, "too long"
.reloc
        .res $300-(*-image)
